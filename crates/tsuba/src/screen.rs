//! Lo que la app tiene de un panel: sus filas, el cursor y la barra, armados con los `Frame` que manda su hilo.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tsuba_term::{Cell, Colocacion, Cursor, Frame, Scrollbar};

/// Las filas van con su versión: la rejilla solo vuelve a armar las que traen otra. Las filas viejas se quedan
/// hasta que llega un cuadro completo.
#[derive(Debug, Default)]
pub struct Screen {
    pub rows: Vec<(u64, Arc<[Cell]>)>,
    pub cursor: Option<Cursor>,
    pub scrollbar: Scrollbar,
    /// Las imágenes de kitty que se ven, todas con sus píxeles.
    pub imagenes: Vec<Colocacion>,
}

impl Screen {
    /// Sube la versión de cada fila que cambió. Un cuadro completo reemplaza todo y trae el alto nuevo.
    pub fn apply(&mut self, f: Frame) {
        if f.full {
            self.rows.clear();
        }
        for (y, cells) in f.rows {
            let y = usize::from(y);
            if y >= self.rows.len() {
                self.rows
                    .resize_with(y + 1, || (next_version(), Arc::from([])));
            }
            self.rows[y] = (next_version(), cells);
        }
        self.cursor = f.cursor;
        self.scrollbar = f.scrollbar;
        match f.imagenes {
            Some(nuevas) => self.imagenes = self.con_pixeles(nuevas),
            // Un cuadro completo sin lista: el panel no tiene imágenes.
            None if f.full => self.imagenes.clear(),
            None => {}
        }
    }

    /// `nuevas` con sus píxeles: los que traen, o los que ya se tenían de la misma imagen (el hilo del panel solo los
    /// manda la primera vez). Una que no trae y no se tenía no se puede dibujar: se deja fuera.
    fn con_pixeles(&self, nuevas: Vec<Colocacion>) -> Vec<Colocacion> {
        nuevas
            .into_iter()
            .filter_map(|mut c| {
                if c.imagen.rgba.is_none() {
                    c.imagen = self
                        .imagenes
                        .iter()
                        .find(|v| v.imagen.generacion == c.imagen.generacion)?
                        .imagen
                        .clone();
                }
                Some(c)
            })
            .collect()
    }

    /// Si ya se ve algo: una celda con texto o el cursor fuera de la esquina. Un panel que se activa manda un cuadro
    /// completo en blanco que todavía no es salida (`tab_life::PorEscribir`).
    pub fn muestra_algo(&self) -> bool {
        self.cursor.is_some_and(|c| c.x > 0 || c.y > 0)
            || self
                .rows
                .iter()
                .any(|(_, r)| r.iter().any(|c| !c.text.trim().is_empty()))
    }
}

/// Una versión que ninguna fila tuvo antes, en ningún panel. Empieza en 1: el 0 queda para lo que no se ha armado.
fn next_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsuba_term::{Attrs, CursorStyle, Width};

    fn row(text: &str) -> Arc<[Cell]> {
        text.chars()
            .map(|c| Cell {
                text: c.to_string().into(),
                fg: [1, 2, 3],
                bg: None,
                attrs: Attrs::default(),
                width: Width::Narrow,
                selected: false,
            })
            .collect()
    }

    fn frame(rows: Vec<(u16, Arc<[Cell]>)>, x: u16, full: bool) -> Frame {
        Frame {
            rows,
            cursor: Some(Cursor {
                x,
                y: 0,
                style: CursorStyle::Block,
                blinking: false,
                wide: false,
            }),
            scrollbar: Scrollbar {
                total: 100 + u64::from(x),
                offset: 0,
                len: 3,
            },
            full,
            imagenes: None,
        }
    }

    fn texts(s: &Screen) -> Vec<&str> {
        s.rows.iter().map(|(_, r)| r[0].text.as_str()).collect()
    }

    #[test]
    fn screen_keeps_old_rows_until_full() {
        let mut s = Screen::default();
        s.apply(frame(
            vec![(0, row("a")), (1, row("b")), (2, row("c"))],
            0,
            true,
        ));
        assert_eq!(texts(&s), vec!["a", "b", "c"]);
        let before: Vec<u64> = s.rows.iter().map(|(v, _)| *v).collect();

        // Lo parcial solo cambia sus filas; las demás conservan la versión.
        s.apply(frame(vec![(1, row("B"))], 1, false));
        assert_eq!(texts(&s), vec!["a", "B", "c"]);
        assert_eq!(s.rows[0].0, before[0]);
        assert_ne!(s.rows[1].0, before[1]);
        assert_eq!(s.rows[2].0, before[2]);
        assert_eq!(s.cursor.map(|c| c.x), Some(1));
        assert_eq!(s.scrollbar.total, 101);

        // Una fila que vuelve a llegar igual también sube de versión: la rejilla no compara contenido.
        let v = s.rows[1].0;
        s.apply(frame(vec![(1, row("B"))], 1, false));
        assert_ne!(s.rows[1].0, v);

        // El completo reemplaza todo y ajusta el alto, y sus versiones son nuevas.
        s.apply(frame(vec![(0, row("x")), (1, row("y"))], 2, true));
        assert_eq!(texts(&s), vec!["x", "y"]);
        assert!(s.rows.iter().all(|(v, _)| !before.contains(v)));
        assert_eq!(s.cursor.map(|c| c.x), Some(2));
    }

    #[test]
    fn partial_row_beyond_the_height_grows_it() {
        // No debería pasar (tras un cambio de tamaño llega un completo), pero no entra en pánico.
        let mut s = Screen::default();
        s.apply(frame(vec![(0, row("a"))], 0, true));
        s.apply(frame(vec![(2, row("c"))], 0, false));
        assert_eq!(s.rows.len(), 3);
        assert!(s.rows[1].1.is_empty());
        assert_eq!(s.rows[2].1[0].text, "c");
    }

    #[test]
    fn images_keep_the_pixels_already_received() {
        use tsuba_term::Imagen;
        let colocada = |generacion, fila, rgba: Option<Arc<[u8]>>| Colocacion {
            imagen: Arc::new(Imagen {
                generacion,
                ancho: 1,
                alto: 1,
                rgba,
            }),
            col: 0,
            fila,
            ancho_px: 8,
            alto_px: 16,
            fuente: [0, 0, 1, 1],
            z: 0,
        };
        let mut s = Screen::default();
        let mut f = frame(vec![], 0, false);
        f.imagenes = Some(vec![colocada(4, 2, Some(Arc::from([9u8; 4])))]);
        s.apply(f);
        // Se movió: llega sin píxeles y se queda con los que ya tenía.
        let mut f = frame(vec![], 0, false);
        f.imagenes = Some(vec![colocada(4, 1, None), colocada(5, 0, None)]);
        s.apply(f);
        assert_eq!(s.imagenes.len(), 1, "la 5 no tiene píxeles: no se dibuja");
        assert_eq!(s.imagenes[0].fila, 1);
        assert_eq!(s.imagenes[0].imagen.rgba.as_deref(), Some(&[9u8; 4][..]));
        // Un cuadro sin lista las deja; uno completo sin lista las quita.
        s.apply(frame(vec![], 0, false));
        assert_eq!(s.imagenes.len(), 1);
        s.apply(frame(vec![], 0, true));
        assert!(s.imagenes.is_empty());
    }
}
