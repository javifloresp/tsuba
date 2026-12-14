//! La hoja del consumo con su registro (boceto `consumo.html`, propuesta 1 «Registro», `.registro`). `sheet_view` la
//! dibuja cuando la hoja trae `Sheet.ledger`:
//! - alta: casi todo el alto del cuerpo, con 24 px arriba y abajo, y al menos de `ANCHO` (`sheet_spec::sheet_rect`);
//! - arriba, lo que no se desplaza: la cabeza, el título, el asiento, los días, los proyectos y los lados, y
//!   «録 · Sesiones» (`arriba`);
//! - abajo, la tabla: su primera fila (`Row::Cells`, sus nombres) fija con su raya, y lo demás en el `scrollable` de
//!   siempre (`sheet_spec::list_view`), que dibuja solo lo que se ve.
//!
//! Si lo de arriba no cabe, se recorta por abajo: la tabla conserva su encabezado y al menos un renglón (`alto`).
//!
//! Las medidas salen del CSS del boceto (px lógicos; la letra de `.hoja` es de 12 con `line-height: 1`, así que cada
//! texto mide lo que su letra).

use iced::Element;
use iced::widget::{column, space};
use tsuba_plugin::{Ledger, Sheet};

use crate::app::Message;
use crate::dossier::ROW_H;
use crate::layout::Rect;
use crate::sheet_spec::{Placed, cabeza_h, cabeza_view, list_view, lista, plate};

/// Lo ancho de la hoja (`.hoja { width: 820px }`): menos, si el cuerpo no da.
pub(crate) const ANCHO: f32 = 820.0;
/// El margen a los lados de todo, la tabla incluida (`padding: … 18px`, `.sesiones { margin: 16px 18px 0 }`).
pub(crate) const PAD_X: f32 = 18.0;

/// La cabeza (`.cabeza { padding: 14px 18px 0 }`): 14 arriba y su fila de 12. El «×» mide 24, pero sus márgenes de −6
/// arriba y abajo (`.ctl`) lo dejan en 12, más que los textos de 11.
pub(crate) const CABEZA: f32 = 14.0 + 12.0;
/// El título (`.titulo { padding: 10px 18px 0 }`): 10 arriba y su fila de 30, lo que mide el rango (botones de 24, 2 de
/// padding y su borde); el título en Fraunces 24 con `line-height: 1.05` mide 25.2.
pub(crate) const TITULO: f32 = 10.0 + 30.0;
/// El asiento (`.asiento`): 24 arriba; el rótulo de 11, 10, el gasto en Fraunces 48, 10 y el cambio de 11; 18 abajo y la
/// doble raya de 4.
pub(crate) const ASIENTO: f32 = 24.0 + 11.0 + 10.0 + 48.0 + 10.0 + 11.0 + 18.0 + 4.0;
/// El rótulo de una sección (`.seccion { padding: 22px 18px 0 }`), como «日 · Por día» o «録 · Sesiones»: 22 arriba y
/// su letra de 11.
pub(crate) const SECCION: f32 = 22.0 + 11.0;
/// Las columnas por día (`.dias { height: 160px }`), con sus márgenes adentro.
pub(crate) const DIAS: f32 = 160.0;
/// Los proyectos, bajo su rótulo: 10 arriba (`padding: 10px 0 0 18px`) y un renglón de 28 (`.proy`) por cada uno, hasta
/// `MAX_PROYECTOS`, y otro por el resto.
pub(crate) const PROY_TOP: f32 = 10.0;
pub(crate) const PROY_H: f32 = 28.0;
pub(crate) const MAX_PROYECTOS: usize = 4;
/// Los lados, a la derecha de los proyectos y bajo su rótulo: la barra partida de 8 con 14 arriba y 4 abajo
/// (`.partida`), y cada lado con 12 arriba y su monto en Fraunces 20 (`.lado`).
pub(crate) const PARTIDA: f32 = 14.0 + 8.0 + 4.0;
pub(crate) const LADO: f32 = 12.0 + 20.0;
/// Entre «録 · Sesiones» y la tabla (`.sesiones { margin-top: 16px }`).
pub(crate) const MESA_TOP: f32 = 16.0;

/// Lo que mide todo lo de arriba de la tabla (cabeza, título, asiento, días, abajo y «録 · Sesiones»), con o sin la
/// columna de los lados (que no se dibuja con menos de dos).
pub(crate) fn arriba(l: &Ledger) -> f32 {
    CABEZA + TITULO + ASIENTO + SECCION + DIAS + abajo(l) + SECCION + MESA_TOP
}

/// Los proyectos y, a su derecha, los lados (`.abajo`, en dos columnas): lo que mida la más alta.
fn abajo(l: &Ledger) -> f32 {
    let filas = l.projects.len().min(MAX_PROYECTOS) + usize::from(l.rest.is_some());
    let proyectos = SECCION + PROY_TOP + filas as f32 * PROY_H;
    if l.sides.len() < 2 {
        return proyectos;
    }
    proyectos.max(SECCION + PARTIDA + l.sides.len() as f32 * LADO)
}

/// Lo que se ve de lo de arriba en la capa `at`, sobre la tabla con su encabezado fijo de `fijo` px
/// (`sheet_spec::cabeza_h`): todo, o lo que deja a la tabla su encabezado y un renglón.
pub(crate) fn alto(l: &Ledger, at: Rect, fijo: f32) -> f32 {
    arriba(l).min(at.h - 2.0 - fijo - ROW_H).max(0.0)
}

/// La capa `id` del plugin `name` con la hoja `s` y su registro `l`, como diga `p`. Lo de arriba va en blanco.
pub(crate) fn vista<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    l: &'a Ledger,
    p: Placed,
) -> Element<'a, Message> {
    let t = lista(s, p.at);
    let fijo = cabeza_h(&s.rows[..t.cabeza]);
    let content = column![
        space().height(alto(l, p.at, fijo)),
        cabeza_view(name, id, s, &p, &t),
        list_view(name, id, s, &p, &t),
    ];
    plate(content, &p)
}

#[cfg(test)]
mod tests {
    use tsuba_plugin::{Rest, Share};

    use super::*;

    fn lado(name: &str) -> Share {
        Share {
            name: name.into(),
            ..Share::default()
        }
    }

    #[test]
    fn the_top_counts_its_bands() {
        let solo = Ledger::default();
        let sin_lados =
            CABEZA + TITULO + ASIENTO + SECCION + DIAS + SECCION + PROY_TOP + SECCION + MESA_TOP;
        assert_eq!(arriba(&solo), sin_lados);
        // Hasta cuatro proyectos y el resto: un renglón cada uno.
        let llenos = Ledger {
            projects: (0..6).map(|i| lado(&format!("p{i}"))).collect(),
            rest: Some(Rest::default()),
            ..Ledger::default()
        };
        assert_eq!(arriba(&llenos), sin_lados + 5.0 * PROY_H);
        // Un lado no se dibuja; dos, sí, junto a los proyectos: cuenta el más alto.
        let uno = Ledger {
            sides: vec![lado("casa")],
            ..Ledger::default()
        };
        assert_eq!(arriba(&uno), sin_lados);
        let dos = Ledger {
            sides: vec![lado("casa"), lado("trabajo")],
            ..Ledger::default()
        };
        let lados = SECCION + PARTIDA + 2.0 * LADO;
        assert_eq!(arriba(&dos), sin_lados - SECCION - PROY_TOP + lados);
        assert_eq!(
            arriba(&Ledger {
                sides: dos.sides.clone(),
                ..llenos.clone()
            }),
            arriba(&llenos)
        );
    }

    #[test]
    fn a_short_layer_cuts_the_top_not_the_table() {
        let l = Ledger::default();
        let at = |h: f32| Rect {
            x: 0.0,
            y: 0.0,
            w: ANCHO,
            h,
        };
        assert_eq!(alto(&l, at(2_000.0), 26.0), arriba(&l));
        assert_eq!(alto(&l, at(300.0), 26.0), 300.0 - 2.0 - 26.0 - ROW_H);
        assert_eq!(alto(&l, at(20.0), 26.0), 0.0);
    }
}
