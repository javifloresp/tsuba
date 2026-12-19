//! Ajustes → Atajos (boceto `ajustes-permisos-atajos.html`): todos los atajos del sistema en dos columnas, con un
//! filtro. Solo se consultan. Salen de `bindings::tabla`, que una prueba compara con lo que hace el teclado.

use iced::keyboard::{Key, Modifiers};
use iced::widget::scrollable::{AbsoluteOffset, Direction, Scrollbar};
use iced::widget::{Column, Row, column, container, operation, row, scrollable, space, text_input};
use iced::{Center, Element, Fill, Size, Task};

use super::temas::{HOJA, Propio, QUIEN, QUIEN_H, con_fondo, sobre_arte};
use super::vista::{TITULO, VERSION, borde, letra};
use crate::app::{App, Message};
use crate::bindings::{Action, Atajo, GITHUB, Os, PREFIJO, tabla};
use crate::cajon::{campo_estilo, plano};
use crate::dossier::{SEC_TOP, desvanece, linea, rotulo, seccion};
use crate::header::{cells, cortar, text_width};
use crate::hojas::Pose;
use crate::idioma::t;
use crate::input::shortcut;
use crate::layout::Dir;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};

/// El id de la sección en `SECCIONES`.
pub const ID: &str = "atajos";

// Las medidas del boceto.

/// La tabla (`.tabla`): su ancho, lo que hay entre las dos columnas, el de cada una y el espacio arriba. Es más ancha
/// que en el boceto, como la galería de Temas: en Linux las teclas van con su nombre y le quitan lugar al del atajo.
const TABLA_W: f32 = 502.0;
const TABLA_GAP: f32 = 22.0;
const COL_W: f32 = (TABLA_W - TABLA_GAP) / 2.0;
const TABLA_ARRIBA: f32 = 6.0;
/// Un renglón (`.at`): su alto, su letra y lo que hay entre el nombre y las teclas.
const RENGLON: f32 = 25.0;
const NOMBRE: f32 = 12.0;
const NOMBRE_GAP: f32 = 10.0;
/// Una tecla (`kbd`): su letra, el alto y lo menos que mide su caja, su margen con el borde, y entre dos.
const TECLA: f32 = 10.5;
const TECLA_H: f32 = 18.0;
const TECLA_MIN: f32 = 18.0;
const TECLA_X: f32 = 6.0;
const TECLA_GAP: f32 = 3.0;
const TECLA_RADIO: f32 = 4.0;
/// La nota del prefijo.
const NOTA: f32 = 10.5;
const NOTA_H: f32 = 16.0;
/// El filtro (`.filtro`).
const FILTRO_ARRIBA: f32 = 16.0;
const FILTRO_H: f32 = 32.0;
const FILTRO_X: f32 = 12.0;
const FILTRO_RADIO: f32 = 8.0;
/// El grabado, como `vista::ARTE`.
pub(super) const ARTE: [f32; 3] = [0.82, 170.0, 40.0];
pub(super) const ARTE_ALPHA: f32 = 0.5;
const PALABRA: &str = "CLAVIS";
const KANJI: &str = "鍵";
/// Los grupos de la columna izquierda; los demás van en la otra.
const IZQUIERDA: [&str; 3] = ["pestanas", "paneles", "proyecto"];
/// El `text_input` del filtro y el `scrollable` de la tabla.
pub(super) const FILTRO_ID: &str = "ajustes-filtro";
const TABLA_ID: &str = "ajustes-atajos";

/// ⌘F (Ctrl+F en Linux), con la sección a la vista, va al filtro. No está en `bindings.rs`: en la terminal, Ctrl+F es
/// del programa.
pub(super) fn es_filtrar(os: Os, key: &Key, mods: Modifiers) -> bool {
    let cmd = match os {
        Os::Mac => Modifiers::LOGO,
        Os::Linux => Modifiers::CTRL,
    };
    mods == cmd && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("f"))
}

impl App {
    /// Cambia el filtro y vuelve al principio de la tabla: lo que se había corrido ya no es el mismo renglón.
    pub(crate) fn filtrar_atajos(&mut self, filtro: String) -> Task<Message> {
        self.ajustes.filtro = filtro;
        operation::scroll_to(TABLA_ID, AbsoluteOffset { x: 0.0, y: 0.0 })
    }
}

/// Una tecla como se lee en `os`: en la Mac, con su signo.
fn signo(os: Os, tecla: &str) -> &str {
    match (os, tecla) {
        (Os::Mac, "Cmd") => "⌘",
        (Os::Mac, "Shift") => "⇧",
        (Os::Mac, "Alt") => "⌥",
        (Os::Mac, "Ctrl") => "⌃",
        (Os::Mac, "Tab") => "⇥",
        (Os::Mac, "Enter") => "↩",
        _ => tecla,
    }
}

/// Un atajo en una sola pieza: «⌘/» en la Mac, «Ctrl+/» en Linux.
pub(crate) fn junto(os: Os, teclas: &str) -> String {
    let signos: Vec<&str> = teclas.split('+').map(|k| signo(os, k)).collect();
    signos.join(if os == Os::Mac { "" } else { "+" })
}

/// La hoja de la sección en `pose`, de `caja`, con lo escrito en el filtro.
pub(super) fn hoja<'a>(
    filtro: &str,
    propio: Propio,
    pose: Pose,
    responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let al = pose.alpha;
    let sistema = match propio.os {
        Os::Mac => "macOS",
        Os::Linux => "Linux",
    };
    let quien = t(lang, "los-de-raccoon").replace("{os}", sistema).replace(
        "{teclas}",
        &junto(propio.os, shortcut(propio.os, Action::Atajos)),
    );
    let izq = column![
        rotulo(format!("{KANJI} · {}", t(lang, "teclado")), al),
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
        sobre_arte(quien, QUIEN[0], QUIEN_H, look::apagado(), al),
        space().height(FILTRO_ARRIBA),
        campo(filtro, propio.os, al, responde, avance, lang),
        space().height(TABLA_ARRIBA),
        columnas(filtro.trim(), propio, al, avance, lang),
    ]
    .width(TABLA_W);
    let meta = [VERSION, t(lang, "teclado"), t(lang, ID), sistema].join(" · ");
    // Sin el kanji grande, que estorbaba a la tabla.
    con_fondo(
        container(izq).padding(HOJA).into(),
        PALABRA,
        "",
        meta,
        pose,
        caja,
    )
}

/// El filtro, con su tecla a la derecha. En la hoja que sale ya no es un campo.
fn campo<'a>(
    filtro: &str,
    os: Os,
    al: f32,
    responde: bool,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let vacio = t(lang, "filtrar-atajos");
    let dentro: Element<'a, Message> = if responde {
        text_input(vacio, filtro)
            .id(FILTRO_ID)
            .on_input(Message::AjustesFiltro)
            .on_paste(Message::AjustesFiltroPegado)
            .font(UI_FONT)
            .size(NOMBRE)
            .padding(0)
            .style(move |_, _| campo_estilo(al))
            .into()
    } else {
        container(letra(vacio, NOMBRE, NOMBRE, fade(look::tenue(), al)))
            .width(Fill)
            .into()
    };
    let cmd_f = junto(os, if os == Os::Mac { "Cmd+F" } else { "Ctrl+F" });
    container(
        row![dentro, tecla(cmd_f, al, avance)]
            .spacing(NOMBRE_GAP)
            .align_y(Center),
    )
    .padding([0.0, FILTRO_X])
    .width(Fill)
    .height(FILTRO_H)
    .align_y(Center)
    .style(move |_| {
        container::Style::default().border(borde(fade(look::borde(), al), FILTRO_RADIO))
    })
    .into()
}

/// Los grupos en sus dos columnas, con los renglones que coinciden con `filtro` por su nombre o por el de su grupo. Si no
/// caben, se desplazan por dentro.
fn columnas<'a>(
    filtro: &str,
    propio: Propio,
    al: f32,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let busca = plano(filtro);
    // «Alt+A Z»: el prefijo es la primera.
    let prefijo = shortcut(propio.os, Action::Zoom).split(' ').next();
    let prefijo = junto(propio.os, prefijo.unwrap_or_default());
    let (mut izq, mut der) = (Vec::new(), Vec::new());
    for grupo in tabla(propio.os).chunk_by(|a, b| a.grupo == b.grupo) {
        let id = grupo[0].grupo;
        if id == GITHUB && !propio.github {
            continue;
        }
        let titulo = t(lang, id).replace("{teclas}", &prefijo);
        let todos = plano(&titulo).contains(&busca);
        let mut salen = grupo
            .iter()
            .filter(|a| todos || plano(t(lang, a.nombre)).contains(&busca))
            .peekable();
        if salen.peek().is_none() {
            continue;
        }
        let col = if IZQUIERDA.contains(&id) {
            &mut izq
        } else {
            &mut der
        };
        col.push(seccion(titulo, al));
        for a in salen {
            col.push(renglon(a, propio.os, al, avance, lang));
            // Los otros dos que dividen no llevan renglón propio.
            if id == PREFIJO && a.acciones == [Action::Split(Dir::Down)] {
                let nota = t(lang, "tambien-dividen").to_owned();
                col.push(sobre_arte(nota, NOTA, NOTA_H, look::apagado(), al));
            }
        }
    }
    if izq.is_empty() && der.is_empty() {
        let nada = t(lang, "ningun-atajo");
        // Se corta lo escrito, no las comillas.
        let letra = avance * NOMBRE / UI_SIZE;
        let cabe = TABLA_W - text_width(cells(&nada.replace("{q}", "")), letra);
        let nada = nada.replace("{q}", &cortar(filtro, letra, cabe));
        return container(sobre_arte(nada, NOMBRE, NOMBRE, look::apagado(), al))
            .padding([SEC_TOP, 0.0])
            .into();
    }
    let [izq, der] = [izq, der].map(|c| Column::with_children(c).width(COL_W));
    let lista = scrollable(row![izq, der].spacing(TABLA_GAP))
        .id(TABLA_ID)
        .direction(Direction::Vertical(Scrollbar::hidden()));
    desvanece(lista, fade(look::alzado(), al))
}

/// Un atajo: su nombre y sus teclas, que nunca se cortan; si no caben los dos, cede el nombre.
fn renglon<'a>(
    atajo: &Atajo,
    os: Os,
    al: f32,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let teclas: Vec<&str> = atajo.teclas.split('+').map(|k| signo(os, k)).collect();
    let miden: f32 = teclas.iter().map(|k| tecla_w(k, avance) + TECLA_GAP).sum();
    let cabe = COL_W - NOMBRE_GAP - miden + TECLA_GAP;
    let nombre = cortar(t(lang, atajo.nombre), avance * NOMBRE / UI_SIZE, cabe);
    let cajas = teclas.into_iter().map(|k| tecla(k.to_owned(), al, avance));
    row![
        sobre_arte(nombre, NOMBRE, NOMBRE, look::suave(), al),
        space().width(Fill),
        Row::with_children(cajas).spacing(TECLA_GAP),
    ]
    .width(COL_W)
    .height(RENGLON)
    .align_y(Center)
    .into()
}

/// Lo que mide la caja de una tecla.
fn tecla_w(tecla: &str, avance: f32) -> f32 {
    (text_width(cells(tecla), avance * TECLA / UI_SIZE) + 2.0 * TECLA_X).max(TECLA_MIN)
}

/// Una tecla en su caja, con el fondo de la placa: sobre el grabado, una coma sola no se leería.
fn tecla<'a>(tecla: String, al: f32, avance: f32) -> Element<'a, Message> {
    let w = tecla_w(&tecla, avance);
    container(letra(tecla, TECLA, TECLA, fade(look::tinta(), al)))
        .center_x(w)
        .center_y(TECLA_H)
        .style(move |_| {
            container::Style::default()
                .background(fade(look::alzado(), al))
                .border(borde(fade(look::linea_suave(), al), TECLA_RADIO))
        })
        .into()
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::Tree;
    use iced::advanced::widget::operation::Outcome;
    use iced::advanced::widget::operation::focusable::count;
    use iced::keyboard;
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::widget::scrollable::RelativeOffset;
    use iced::{Rectangle, window};
    use iced_runtime::Action as Hace;
    use tsuba_plugin::{FromPlugin, VERSION as PROTOCOLO};

    use super::super::temas::tests::{lugar, rueda, rueda_en, textos};
    use super::super::tests::{CHICA, abierta, acciones, en, flecha, vista_de};
    use super::super::{Ajustes, TAMANO};
    use super::*;
    use crate::app::tests::app;
    use crate::bindings::{Bindings, tabla};
    use crate::font::ancho;
    use crate::header::tests::{is, px, render, render_en};
    use crate::look::tests::Hueso;
    use crate::palette::tests::{Ui, fraunces, space_mono};
    use crate::panel_proyecto::tests::{donde, hay};

    /// Una app de `os`, en `lang`.
    fn de(os: Os, lang: &'static str) -> App {
        space_mono();
        fraunces();
        let mut app = app();
        app.en_os(os);
        app.lang = lang;
        app
    }

    /// Con los ajustes abiertos en Atajos, la hoja quieta y el plugin de GitHub.
    fn en_atajos(os: Os, lang: &'static str) -> (App, window::Id) {
        let mut app = de(os, lang);
        saluda(&mut app, &["github-prs", "github-issues"]);
        let id = abierta(&mut app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        app.ajustes.cambio = None;
        (app, id)
    }

    fn saluda(app: &mut App, atajos: &[&str]) {
        let hello = FromPlugin::Hello {
            version: PROTOCOLO,
            name: "github".into(),
            shortcuts: atajos.iter().map(|a| (*a).to_owned()).collect(),
        };
        let _ = app.update(Message::Plugin("github".into(), hello));
    }

    /// Lo que manda el teclado con `key`, que con sus modificadores da `modified`, y con el texto `text`.
    fn pulsa(key: &str, modified: &str, modifiers: Modifiers, text: &str) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: Key::Character(key.into()),
            modified_key: Key::Character(modified.into()),
            physical_key: Physical::Code(Code::KeyF),
            location: keyboard::Location::Standard,
            modifiers,
            text: Some(text.into()),
            repeat: false,
        }
    }

    /// El modificador de los atajos de los ajustes.
    fn cmd(os: Os) -> Modifiers {
        match os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL,
        }
    }

    /// Escribe en el filtro, como si tuviera el foco.
    fn filtra(app: &mut App, filtro: &str) {
        let _ = app.update(Message::AjustesFiltro(filtro.to_owned()));
    }

    /// Lo que se lee en la tabla: cada renglón, con su nombre y sus teclas, columna por columna y de arriba abajo. Un
    /// título y la nota van sin teclas.
    fn renglones(app: &App) -> Vec<(String, Vec<String>, Vec<Rectangle>)> {
        let ts = textos(app);
        let (tabla, ..) = rueda(app, Task::none());
        let mut en_tabla: Vec<_> = ts
            .into_iter()
            .filter(|(t, r)| !t.is_empty() && r.x >= tabla.x && r.y >= tabla.y)
            .map(|(t, r)| {
                let col = usize::from(r.x >= tabla.x + COL_W);
                ((col, r.center_y().round() as i32, r.x as i32), t, r)
            })
            .collect();
        en_tabla.sort_by_key(|(lugar, ..)| *lugar);
        let mut filas: Vec<((usize, i32), _)> = Vec::new();
        for ((col, y, _), t, r) in en_tabla {
            match filas.last_mut() {
                Some(((c, de), (_, teclas, rects))) if *c == col && (y - *de).abs() <= 3 => {
                    let (teclas, rects): (&mut Vec<String>, &mut Vec<Rectangle>) = (teclas, rects);
                    teclas.push(t);
                    rects.push(r);
                }
                _ => filas.push(((col, y), (t, Vec::new(), vec![r]))),
            }
        }
        filas.into_iter().map(|(_, fila)| fila).collect()
    }

    fn nombres(app: &App) -> Vec<String> {
        renglones(app).into_iter().map(|(n, ..)| n).collect()
    }

    #[test]
    fn cmd_slash_opens_shortcuts() {
        for os in [Os::Mac, Os::Linux] {
            let shift = cmd(os) | Modifiers::SHIFT;
            // La tecla «/», y ⇧7 en un teclado latinoamericano.
            for barra in [pulsa("/", "/", cmd(os), "/"), pulsa("7", "/", shift, "/")] {
                let mut app = de(os, "es");
                // Cerrada: la abre ahí, sin pasar por la sección de antes. En Linux, tras saber el monitor de la
                // principal.
                let mut hechas = acciones(app.update(Message::Key(barra.clone())));
                if os == Os::Linux {
                    assert_eq!(app.ajustes.ventana, None);
                    hechas = acciones(app.update(Message::AjustesPantalla(None)));
                }
                let id = app.ajustes.ventana.expect("se abrió");
                assert!(hechas.iter().any(|h| matches!(
                    h,
                    Hace::Window(iced_runtime::window::Action::Open(i, ..)) if *i == id
                )));
                assert_eq!(app.ajustes.elegida, lugar(ID));
                assert_eq!(app.ajustes.cambio, None);
                assert_eq!(super::super::tests::mandado(&app), []);
                // Abierta en otra sección, desde la principal y desde ella misma: cambia, y le da el foco.
                let principal = app.window_id.expect("la principal");
                for desde in [principal, id] {
                    let _ = app.update(Message::AjustesElegir(0));
                    let hechas = acciones(app.update(en(desde, Message::Key(barra.clone()))));
                    assert_eq!(app.ajustes.elegida, lugar(ID), "{os:?}");
                    assert!(hechas.iter().any(|h| matches!(
                        h,
                        Hace::Window(iced_runtime::window::Action::GainFocus(i)) if *i == id
                    )));
                }
                // En Atajos se queda.
                let _ = app.update(en(id, Message::Key(barra)));
                assert_eq!(
                    (app.ajustes.elegida, app.ajustes.ventana),
                    (lugar(ID), Some(id))
                );
            }
            // En uno de EE. UU. ⇧7 es «&».
            let mut app = de(os, "es");
            let _ = app.update(Message::Key(pulsa("7", "&", shift, "&")));
            assert_eq!(app.ajustes.ventana, None);
        }
    }

    #[test]
    fn the_filter_ignores_accents_and_says_nothing_matched() {
        let (mut app, _) = en_atajos(Os::Mac, "es");
        let todo = nombres(&app);
        // Si coincide el grupo, salen todos los suyos; los demás, por su nombre. Los grupos sin ninguno se esconden.
        let pestanas = [
            "PESTAÑAS",
            "Nueva",
            "Ir a la 1–9",
            "Siguiente",
            "Anterior",
            "Mover antes",
            "Mover después",
            "Cerrar el panel",
            "PREFIJO ⌥A, LUEGO",
            "Nombrar la pestaña",
        ];
        for filtro in ["pestaña", "pestana", "PEST", "  pestan ", "pestan\u{303}a"] {
            filtra(&mut app, filtro);
            assert_eq!(nombres(&app), pestanas, "{filtro}");
        }
        filtra(&mut app, "cajon");
        assert_eq!(
            nombres(&app),
            ["PROYECTO", "Cajón", "PREFIJO ⌥A, LUEGO", "Cajón"]
        );
        // Solo espacios es como nada.
        filtra(&mut app, "  ");
        assert_eq!(nombres(&app), todo);
        // Busca en el idioma que se ve.
        filtra(&mut app, "tab");
        assert!(!hay(&textos(&app), "Nueva"));
        app.lang = "en";
        assert_eq!(nombres(&app)[..2], ["TABS", "New"]);

        for (lang, dice) in [
            ("es", "Ningún atajo con «xyz»"),
            ("en", "No shortcut matches “xyz”"),
        ] {
            app.lang = lang;
            filtra(&mut app, " xyz");
            let ts = textos(&app);
            donde(&ts, dice);
            assert!(!ts.iter().any(|(t, _)| t == "⇧"), "ningún renglón");
        }
        // Uno muy largo se corta, y las comillas cierran.
        filtra(&mut app, &"ñandú ".repeat(40));
        let ts = textos(&app);
        let (dice, r) = ts
            .iter()
            .find(|(t, _)| t.starts_with("No shortcut matches “ñandú") && t.ends_with("…”"))
            .expect("cortado");
        assert!(ancho(dice, UI_FONT, NOMBRE) <= TABLA_W, "{r:?}");
    }

    #[test]
    fn cmd_f_focuses_the_filter() {
        for os in [Os::Mac, Os::Linux] {
            // En Linux, con Ctrl, el texto de la F es un carácter de control; el de la coma, la coma.
            let f = pulsa("f", "f", cmd(os), if os == Os::Mac { "f" } else { "\u{6}" });
            let modificadores = keyboard::Event::ModifiersChanged;
            let (mut app, id) = en_atajos(os, "es");
            let mut ui = Ui::de(&app, id);
            assert!(!ui.focused(&app, FILTRO_ID), "al entrar no lo tiene");
            ui.teclea(&mut app, modificadores(cmd(os)));
            // Dos veces: la segunda, con el foco ya en el campo.
            for _ in 0..2 {
                ui.teclea(&mut app, f.clone());
                assert!(ui.focused(&app, FILTRO_ID), "{os:?}");
                assert_eq!(app.ajustes.filtro, "", "{os:?}");
            }
            // Ningún otro acorde deja su letra, y ⌘/ vale con el foco ahí.
            ui.teclea(&mut app, pulsa(",", ",", cmd(os), ","));
            let barra = if os == Os::Mac { "/" } else { "\u{1f}" };
            ui.teclea(&mut app, pulsa("/", "/", cmd(os), barra));
            assert_eq!(app.ajustes.filtro, "", "{os:?}");
            assert_eq!(
                (app.ajustes.elegida, app.ajustes.ventana),
                (lugar(ID), Some(id))
            );
            ui.teclea(&mut app, modificadores(Modifiers::empty()));
            for c in ["f", "o"] {
                ui.teclea(&mut app, pulsa(c, c, Modifiers::empty(), c));
            }
            assert_eq!(app.ajustes.filtro, "fo", "{os:?}");
            // El primer Esc borra el filtro y el segundo cierra la ventana.
            ui.teclea(&mut app, flecha(Named::Escape));
            assert_eq!(app.ajustes.filtro, "");
            assert_eq!(app.ajustes.ventana, Some(id));
            assert!(ui.focused(&app, FILTRO_ID), "{os:?}: se sigue escribiendo");
            ui.teclea(&mut app, flecha(Named::Escape));
            assert_eq!(app.ajustes.ventana, None, "{os:?}");

            // En otra sección no hace nada, y en la principal, en Linux, es del programa.
            let (mut app, id) = en_atajos(os, "es");
            let _ = app.update(Message::AjustesElegir(0));
            let hechas = acciones(app.update(en(id, Message::Key(f.clone()))));
            assert!(hechas.is_empty(), "{os:?}");
            let mut b = Bindings::new(os);
            let tecla = Key::Character("f".into());
            let va = b.resolve(&tecla, &tecla, cmd(os), false);
            assert!(!matches!(va, crate::bindings::Resolved::Action(_)));
        }
    }

    #[test]
    fn tab_leaves_the_filter() {
        // El campo no se queda con Tab: llega como tecla, y el foco pasa a lo que sigue.
        let (mut app, id) = en_atajos(Os::Mac, "es");
        let mut ui = Ui::de(&app, id);
        ui.hace(&app, operation::focus(FILTRO_ID));
        assert!(ui.focused(&app, FILTRO_ID));
        let task = app.update(en(id, Message::Key(flecha(Named::Tab))));
        ui.hace(&app, task);
        assert!(!ui.focused(&app, FILTRO_ID));
        let cuenta = ui.run(&app, &mut count());
        assert!(
            matches!(cuenta, Outcome::Some(c) if c.focused.is_some()),
            "otro tiene el foco"
        );
    }

    #[test]
    fn the_filter_is_forgotten() {
        let (mut app, id) = en_atajos(Os::Mac, "es");
        let otra = |app: &mut App| {
            let _ = app.update(Message::AjustesElegir(0));
        };
        let cierra = move |app: &mut App| {
            let _ = app.update(en(id, Message::CloseRequested));
        };
        let se_cerro = move |app: &mut App| {
            let _ = app.update(Message::VentanaCerrada(id));
        };
        let deja: [&dyn Fn(&mut App); 3] = [&otra, &cierra, &se_cerro];
        for deja in deja {
            app.ajustes = Ajustes {
                ventana: Some(id),
                elegida: lugar(ID),
                filtro: "foco".into(),
                ..Ajustes::default()
            };
            deja(&mut app);
            assert_eq!(app.ajustes.filtro, "");
        }
    }

    #[test]
    fn github_shortcuts_only_with_the_plugin() {
        let (mut app, _) = en_atajos(Os::Mac, "es");
        let con = nombres(&app);
        for n in ["GITHUB", "PR del proyecto", "Issues del proyecto"] {
            assert!(con.iter().any(|t| t == n), "{n}");
        }
        saluda(&mut app, &[]);
        let sin = nombres(&app);
        assert_eq!(sin.len(), con.len() - 3);
        assert!(
            !sin.iter()
                .any(|n| n.contains("GITHUB") || n.contains("PR del"))
        );
        filtra(&mut app, "github");
        assert!(hay(&textos(&app), "Ningún atajo con «github»"));
    }

    /// Lo que debe leerse en la tabla de `os`, sin cortar: los títulos, los renglones y la nota del prefijo.
    fn esperados(os: Os, lang: &'static str) -> Vec<(String, Vec<String>)> {
        let titulo = |g: &'static str| {
            let prefijo = if os == Os::Mac { "⌥A" } else { "ALT+A" };
            t(lang, g).to_uppercase().replace("{TECLAS}", prefijo)
        };
        let tabla = tabla(os);
        let mut filas = Vec::new();
        for g in [
            "pestanas", "paneles", "proyecto", "agentes", "github", "app", "prefijo",
        ] {
            filas.push((titulo(g), vec![]));
            for a in tabla.iter().filter(|a| a.grupo == g) {
                let teclas = a.teclas.split('+').map(|k| match (os, k) {
                    (Os::Linux, k) => k,
                    (_, "Cmd") => "⌘",
                    (_, "Shift") => "⇧",
                    (_, "Alt") => "⌥",
                    (_, "Ctrl") => "⌃",
                    (_, "Tab") => "⇥",
                    (_, "Enter") => "↩",
                    (_, k) => k,
                });
                filas.push((
                    t(lang, a.nombre).to_owned(),
                    teclas.map(str::to_owned).collect(),
                ));
                if g == "prefijo" && a.teclas == "-" {
                    filas.push((t(lang, "tambien-dividen").to_owned(), vec![]));
                }
            }
        }
        filas
    }

    #[test]
    fn two_columns_fit_620() {
        for (os, lang) in [
            (Os::Mac, "es"),
            (Os::Mac, "en"),
            (Os::Linux, "es"),
            (Os::Linux, "en"),
        ] {
            // Con la ventana entera, la tabla se ve sin correrla; en una pantalla chica, se corre.
            let (mut app, _) = en_atajos(os, lang);
            let (ve, adentro, _) = rueda(&app, Task::none());
            assert!(
                adentro.height <= ve.height,
                "{os:?} {lang}: {adentro:?} en {ve:?}"
            );
            app.ajustes.tamano = CHICA;
            let filas = renglones(&app);
            let esperados = esperados(os, lang);
            assert_eq!(filas.len(), esperados.len(), "{os:?} {lang}");
            for ((nombre, teclas, rects), (entero, quiere)) in filas.iter().zip(&esperados) {
                assert_eq!(teclas, quiere, "{os:?} {lang}: {entero}");
                let empieza = rects[0].x;
                let fin = empieza + COL_W;
                // Una tecla nunca se corta: su letra cabe en su caja, y la caja en su columna.
                for (tecla, r) in teclas.iter().zip(&rects[1..]) {
                    let mide = ancho(tecla, UI_FONT, TECLA);
                    assert!(r.width + 0.5 >= mide, "{os:?} {tecla}: {r:?} y mide {mide}");
                    assert!(r.x + r.width + 1.0 <= fin, "{os:?} {entero}: {r:?}");
                }
                let hasta = rects.get(1).map_or(fin, |r| r.x);
                assert!(empieza + ancho(nombre, UI_FONT, NOMBRE) <= hasta || quiere.is_empty());
                // Un nombre se corta solo en Linux, y si de verdad no cabe.
                if nombre != entero {
                    assert_eq!(os, Os::Linux, "{lang}: {nombre}");
                    assert!(nombre.ends_with('…'), "{nombre}");
                    assert!(
                        empieza + ancho(entero, UI_FONT, NOMBRE) > hasta - 18.0,
                        "{entero}"
                    );
                }
                if quiere.is_empty() {
                    assert!(empieza + rects[0].width <= fin, "{entero}");
                }
            }
            // La ventana de la tabla deja el margen de abajo, y al final se ve el último renglón entero.
            let al_final = operation::snap_to(TABLA_ID, RelativeOffset::END);
            let (ve, adentro, corrido) = rueda(&app, al_final);
            assert!(ve.y + ve.height <= CHICA.height - HOJA.bottom, "{ve:?}");
            assert!(adentro.height > ve.height && corrido.y > 0.0);
            let ultimo = filas.iter().map(|f| f.2[0].center_y()).fold(0.0, f32::max);
            assert!(ultimo + RENGLON / 2.0 - corrido.y <= ve.y + ve.height + 0.5);
        }
    }

    #[test]
    fn the_table_fades_until_its_end() {
        let _hueso = Hueso;
        let (mut app, _) = en_atajos(Os::Mac, "es");
        app.ajustes.tamano = CHICA;
        // «Worktrees» no es el último renglón, pero su primera tecla está sobre la placa, sin grabado.
        let tecla = renglones(&app)
            .into_iter()
            .find(|(n, ..)| n == "Worktrees")
            .map(|(.., rects)| rects[1])
            .expect("está");
        let mut tree = Tree::empty();
        let ve = rueda_en(&app, &mut tree, Task::none())[0].0;
        // Lo más claro que se ve en esa tecla, con la tabla corrida por `task`.
        let tinta = |tree: &mut Tree, task| {
            let y = tecla.y - rueda_en(&app, tree, task)[0].2.y;
            assert!(y + tecla.height < ve.y + ve.height);
            let pixels = render_en(tree, vista_de(&app), CHICA);
            (y as usize..(y + tecla.height) as usize)
                .flat_map(|y| {
                    (tecla.x as usize..(tecla.x + tecla.width) as usize).map(move |x| (x, y))
                })
                .map(|(x, y)| px(&pixels, CHICA.width, x as f32, y as f32)[0])
                .max()
        };
        // Al pie de la tabla, con más abajo, se desvanece; al final, no.
        let y = tecla.y + tecla.height + 2.0 - (ve.y + ve.height);
        let al_pie = operation::scroll_to(TABLA_ID, AbsoluteOffset { x: 0.0, y });
        let al_final = operation::snap_to(TABLA_ID, RelativeOffset::END);
        let (pie, fin) = (tinta(&mut tree, al_pie), tinta(&mut tree, al_final));
        assert!(pie.unwrap() < fin.unwrap() / 2, "{pie:?} y {fin:?}");
        let corrido = |app: &App, tree: &mut Tree, task| rueda_en(app, tree, task)[0].2.y;
        assert!(corrido(&app, &mut tree, Task::none()) > 0.0);
        // Al filtrar se vuelve al principio.
        let task = app.update(Message::AjustesFiltro("e".into()));
        assert_eq!(corrido(&app, &mut tree, task), 0.0);
        // Lo que cabe entero no se desvanece ni deja lugar de más.
        filtra(&mut app, "cajon");
        let (ve, adentro, _) = rueda(&app, Task::none());
        assert_eq!(ve.height, adentro.height);
    }

    #[test]
    fn the_sheet_matches_the_sketch() {
        let _hueso = Hueso;
        for (os, lang, dice) in [
            (
                Os::Mac,
                "es",
                [
                    "鍵 · TECLADO",
                    "Atajos",
                    "macOS · los de Raccoon · ⌘/ abre esta sección",
                    "⌘F",
                    "PREFIJO ⌥A, LUEGO",
                    "% y \" también dividen, como en tmux",
                ],
            ),
            (
                Os::Linux,
                "en",
                [
                    "鍵 · KEYBOARD",
                    "Shortcuts",
                    "Linux · same as Raccoon · Ctrl+/ opens this section",
                    "Ctrl+F",
                    "PREFIX ALT+A, THEN",
                    "% and \" also split, as in tmux",
                ],
            ),
        ] {
            let (app, _) = en_atajos(os, lang);
            let ts = textos(&app);
            for t in dice.iter().chain(&["CLAVIS"]) {
                donde(&ts, t);
            }
            // El kanji va en el rótulo y en la columna de las secciones; el grande estorbaría a la tabla.
            assert!(!ts.iter().any(|(t, r)| t == KANJI && r.x > 300.0));
        }
        // Cada tecla va en su caja, de 1 px en la línea suave. La T de «Nueva» está sobre la placa, sin grabado.
        let (mut app, _) = en_atajos(Os::Mac, "es");
        let pixels = render(vista_de(&app), TAMANO);
        let letra = donde(&textos(&app), "T");
        let (placa, linea) = (look::alzado(), look::linea_suave());
        let mezcla = |p: f32, l: f32| p * (1.0 - linea.a) + l * linea.a;
        let orilla = iced::Color::from_rgb(
            mezcla(placa.r, linea.r),
            mezcla(placa.g, linea.g),
            mezcla(placa.b, linea.b),
        );
        for lado in [-1.0, 1.0] {
            let en = |dx: i32| {
                let x = letra.center_x() + lado * dx as f32;
                px(&pixels, TAMANO.width, x, letra.center_y())
            };
            let hasta = (6..14).find(|&dx| !is(en(dx), placa)).expect("la caja");
            assert!(is(en(hasta), orilla), "{:?} y no {orilla:?}", en(hasta));
        }
        // Con el fondo de la placa: sobre el grabado, una coma sola no se leería. La hoja del sistema en que se corre:
        // fuera de la Mac, «↩» sale de la fuente de emoji, en color y más ancho que su caja.
        let aqui = if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        };
        let (hoja, _) = en_atajos(aqui, "es");
        let pixels = render(vista_de(&hoja), TAMANO);
        for (_, _, rects) in renglones(&hoja) {
            // Los que se ven enteros: ni más abajo de la ventana ni en el desvanecido.
            for r in rects[1..].iter().filter(|r| r.y < 555.0) {
                let p = px(&pixels, TAMANO.width, r.x - 2.0, r.center_y());
                assert!(is(p, placa), "{r:?}: {p:?}");
            }
        }
        // El grabado trae tinta hasta su orilla: se desvanece ahí sin dejar una raya.
        filtra(&mut app, "cerrar");
        let pixels = render(vista_de(&app), TAMANO);
        for (x, y) in (733..738).flat_map(|x| (300..600).map(move |y| (x, y))) {
            let p = px(&pixels, TAMANO.width, x as f32, y as f32);
            assert!(is(p, placa), "({x}, {y}): {p:?}");
        }
    }
}
