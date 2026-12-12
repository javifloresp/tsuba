//! Árbol de divisiones: dónde va cada panel, por dónde pasan los divisores y quién es el vecino en cada
//! dirección. Es puro: no sabe de Iced ni de la GPU. Todo se mide en px lógicos.

use serde::{Deserialize, Serialize};

use crate::grid::PaneId;

/// Un rectángulo en px lógicos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Hacia dónde queda el panel nuevo de una división: a la derecha (lado a lado) o abajo (uno sobre otro). Va en el
/// acomodo guardado (`acomodo.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    Right,
    Down,
}

/// Dirección para mover el foco al panel vecino.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Left,
    Down,
    Up,
    Right,
}

/// Un nodo del árbol: un panel, o una división en dos con la fracción que le toca a `a`.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        dir: Dir,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Un divisor entre los dos lados de una división. `path` lleva de la raíz a esa división: `false` baja por
/// `a`, `true` por `b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub path: Vec<bool>,
    pub dir: Dir,
    pub rect: Rect,
}

/// Separación entre dos paneles vecinos, en px lógicos. Es el ancho del divisor.
pub const GAP: f32 = 1.0;

impl Node {
    /// Divide la hoja `target`: queda en `a` y el panel `new` en `b`, mitad y mitad. `false` si no está.
    pub fn split(&mut self, target: PaneId, dir: Dir, new: PaneId) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::Split {
                    dir,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(target)),
                    b: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(target, dir, new) || b.split(target, dir, new),
        }
    }

    /// Quita la hoja `target` y su hermano ocupa el lugar de la división. `false` si era la única hoja o si
    /// no está.
    pub fn remove(&mut self, target: PaneId) -> bool {
        let Node::Split { a, b, .. } = self else {
            return false;
        };
        let survivor = if **a == Node::Leaf(target) {
            std::mem::replace(b.as_mut(), Node::Leaf(target))
        } else if **b == Node::Leaf(target) {
            std::mem::replace(a.as_mut(), Node::Leaf(target))
        } else {
            return a.remove(target) || b.remove(target);
        };
        *self = survivor;
        true
    }

    /// Los paneles en orden: de izquierda a derecha y de arriba abajo.
    pub fn leaves(&self) -> Vec<PaneId> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => {
                let mut out = a.leaves();
                out.extend(b.leaves());
                out
            }
        }
    }

    /// El rect de cada panel dentro de `area`, en el orden de `leaves`. `min` es una celda: ningún rect mide
    /// menos. Si no caben, los que sobran se agrandan hasta `min` dentro de `area` aunque se encimen.
    pub fn rects(&self, area: Rect, min: (f32, f32)) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.collect_rects(area, area, min, &mut out);
        out
    }

    /// El panel vecino de `from` hacia `toward`: de las hojas que tocan ese borde de `from`, la que más se
    /// encima en el otro eje. Un empate (con un px de tolerancia, el que deja una mitad impar) lo gana la de
    /// arriba o la de la izquierda.
    pub fn neighbor(&self, area: Rect, from: PaneId, toward: Toward) -> Option<PaneId> {
        let rects = self.rects(area, (0.0, 0.0));
        let (_, f) = *rects.iter().find(|(id, _)| *id == from)?;
        let touching = |c: &Rect| {
            let edge = match toward {
                Toward::Left => c.x + c.w + GAP - f.x,
                Toward::Right => f.x + f.w + GAP - c.x,
                Toward::Up => c.y + c.h + GAP - f.y,
                Toward::Down => f.y + f.h + GAP - c.y,
            };
            edge.abs() < 0.5
        };
        let overlap = |c: &Rect| match toward {
            Toward::Left | Toward::Right => (f.y + f.h).min(c.y + c.h) - f.y.max(c.y),
            Toward::Up | Toward::Down => (f.x + f.w).min(c.x + c.w) - f.x.max(c.x),
        };
        let start = |c: &Rect| match toward {
            Toward::Left | Toward::Right => c.y,
            Toward::Up | Toward::Down => c.x,
        };
        let mut candidates: Vec<(f32, f32, PaneId)> = rects
            .iter()
            .filter(|(id, c)| *id != from && touching(c) && overlap(c) > 0.0)
            .map(|(id, c)| (start(c), overlap(c), *id))
            .collect();
        candidates.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut best: Option<(f32, PaneId)> = None;
        for (_, over, id) in candidates {
            if best.is_none_or(|(top, _)| over > top + GAP) {
                best = Some((over, id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Un divisor por cada división, en preorden: primero el de la raíz.
    pub fn dividers(&self, area: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        self.collect_dividers(area, &mut Vec::new(), &mut out);
        out
    }

    /// Cambia la fracción de la división en `path`, limitada a `0.1..=0.9`. No hace nada si `path` no lleva a
    /// una división o si `ratio` es NaN.
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if ratio.is_nan() {
            return;
        }
        let mut node = self;
        for &side in path {
            let Node::Split { a, b, .. } = node else {
                return;
            };
            node = if side { b } else { a };
        }
        if let Node::Split { ratio: r, .. } = node {
            *r = ratio.clamp(0.1, 0.9);
        }
    }

    /// El rect de la división en `path`, el que se reparte entre sus dos lados. `None` si `path` no lleva a una
    /// división.
    pub fn split_rect(&self, area: Rect, path: &[bool]) -> Option<Rect> {
        let (mut node, mut r) = (self, area);
        for &side in path {
            let Node::Split { dir, ratio, a, b } = node else {
                return None;
            };
            let (ra, _, rb) = cut(r, *dir, *ratio);
            (node, r) = if side {
                (b.as_ref(), rb)
            } else {
                (a.as_ref(), ra)
            };
        }
        matches!(node, Node::Split { .. }).then_some(r)
    }

    fn collect_rects(&self, r: Rect, area: Rect, min: (f32, f32), out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Leaf(id) => out.push((*id, fit(r, area, min))),
            Node::Split { dir, ratio, a, b } => {
                let (ra, _, rb) = cut(r, *dir, *ratio);
                a.collect_rects(ra, area, min, out);
                b.collect_rects(rb, area, min, out);
            }
        }
    }

    fn collect_dividers(&self, r: Rect, path: &mut Vec<bool>, out: &mut Vec<Divider>) {
        let Node::Split { dir, ratio, a, b } = self else {
            return;
        };
        let (ra, gap, rb) = cut(r, *dir, *ratio);
        out.push(Divider {
            path: path.clone(),
            dir: *dir,
            rect: gap,
        });
        path.push(false);
        a.collect_dividers(ra, path, out);
        path.pop();
        path.push(true);
        b.collect_dividers(rb, path, out);
        path.pop();
    }
}

/// Parte `r` en `a`, el hueco del divisor y `b`. A `a` le toca `ratio` de lo que queda tras el hueco, en px
/// enteros hacia abajo; el resto es de `b`. Un rect más chico que el hueco deja los dos lados en cero.
fn cut(r: Rect, dir: Dir, ratio: f32) -> (Rect, Rect, Rect) {
    match dir {
        Dir::Right => {
            let avail = (r.w - GAP).max(0.0);
            let aw = (avail * ratio).floor();
            (
                Rect { w: aw, ..r },
                Rect {
                    x: r.x + aw,
                    w: GAP,
                    ..r
                },
                Rect {
                    x: r.x + aw + GAP,
                    w: avail - aw,
                    ..r
                },
            )
        }
        Dir::Down => {
            let avail = (r.h - GAP).max(0.0);
            let ah = (avail * ratio).floor();
            (
                Rect { h: ah, ..r },
                Rect {
                    y: r.y + ah,
                    h: GAP,
                    ..r
                },
                Rect {
                    y: r.y + ah + GAP,
                    h: avail - ah,
                    ..r
                },
            )
        }
    }
}

/// Si al partir `r` hacia `dir` las dos mitades miden al menos `min`.
pub fn halves_fit(r: Rect, dir: Dir, min: (f32, f32)) -> bool {
    let (a, _, b) = cut(r, dir, 0.5);
    [a, b].iter().all(|h| h.w >= min.0 && h.h >= min.1)
}

/// Agranda `r` hasta `min` y lo corre hacia el origen para que no se salga de `area`. Si `area` es más chica
/// que `min`, el rect empieza en su esquina y se sale.
fn fit(r: Rect, area: Rect, min: (f32, f32)) -> Rect {
    let w = r.w.max(min.0);
    let h = r.h.max(min.1);
    Rect {
        x: r.x.min(area.x + area.w - w).max(area.x),
        y: r.y.min(area.y + area.h - h).max(area.y),
        w,
        h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(w: f32, h: f32) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        }
    }

    /// `1 | (2 / 3)`: el 1 a la izquierda; el 2 arriba y el 3 abajo a la derecha.
    fn one_beside_two_over_three() -> Node {
        let mut root = Node::Leaf(1);
        assert!(root.split(1, Dir::Right, 2));
        assert!(root.split(2, Dir::Down, 3));
        root
    }

    #[test]
    fn split_right_halves_width() {
        let mut root = Node::Leaf(1);
        assert!(root.split(1, Dir::Right, 2));
        assert!(!root.split(9, Dir::Right, 3), "no hay hoja 9");
        assert_eq!(root.leaves(), vec![1, 2]);

        let rects = root.rects(area(801.0, 600.0), (9.0, 18.0));
        assert_eq!(
            rects,
            vec![
                (
                    1,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 400.0,
                        h: 600.0
                    }
                ),
                (
                    2,
                    Rect {
                        x: 401.0,
                        y: 0.0,
                        w: 400.0,
                        h: 600.0
                    }
                ),
            ]
        );
    }

    #[test]
    fn remove_collapses_parent() {
        let mut root = one_beside_two_over_three();
        assert!(root.remove(2));
        assert_eq!(
            root,
            Node::Split {
                dir: Dir::Right,
                ratio: 0.5,
                a: Box::new(Node::Leaf(1)),
                b: Box::new(Node::Leaf(3)),
            }
        );
        assert!(!root.remove(2), "ya no está");
        assert_eq!(root.leaves(), vec![1, 3]);
    }

    #[test]
    fn remove_last_returns_false() {
        let mut root = Node::Leaf(1);
        assert!(!root.remove(1));
        assert_eq!(root, Node::Leaf(1));
    }

    #[test]
    fn neighbor_picks_overlapping_pane() {
        let root = one_beside_two_over_three();
        let a = area(801.0, 600.0);
        // El alto de 600 deja 299 arriba y 300 abajo: un px de diferencia cuenta como empate y gana el de arriba.
        assert_eq!(root.neighbor(a, 1, Toward::Right), Some(2));
        assert_eq!(root.neighbor(a, 3, Toward::Up), Some(2));
        assert_eq!(root.neighbor(a, 2, Toward::Down), Some(3));
        assert_eq!(root.neighbor(a, 3, Toward::Left), Some(1));
        assert_eq!(root.neighbor(a, 1, Toward::Left), None);
        assert_eq!(root.neighbor(a, 1, Toward::Up), None);
        assert_eq!(root.neighbor(a, 2, Toward::Right), None);
        assert_eq!(root.neighbor(a, 9, Toward::Right), None, "no hay hoja 9");

        // Si uno se encima claramente más, gana aunque esté abajo.
        let mut skewed = one_beside_two_over_three();
        skewed.set_ratio(&[true], 0.2);
        assert_eq!(skewed.neighbor(a, 1, Toward::Right), Some(3));
    }

    #[test]
    fn ratio_is_clamped() {
        let mut root = one_beside_two_over_three();
        root.set_ratio(&[], 0.0);
        root.set_ratio(&[true], 5.0);
        root.set_ratio(&[false], 0.3); // apunta a una hoja: no hace nada
        root.set_ratio(&[true, true, true], 0.3); // no existe: no hace nada
        let Node::Split { ratio, b, .. } = &root else {
            panic!("la raíz es una división")
        };
        assert_eq!(*ratio, 0.1);
        let Node::Split { ratio, .. } = b.as_ref() else {
            panic!("b es una división")
        };
        assert_eq!(*ratio, 0.9);

        // Un NaN (un arrastre sobre un ancho cero) no cambia nada.
        root.set_ratio(&[], f32::NAN);
        let Node::Split { ratio, .. } = &root else {
            panic!("la raíz es una división")
        };
        assert_eq!(*ratio, 0.1);
    }

    #[test]
    fn dividers_match_splits() {
        let root = one_beside_two_over_three();
        let dividers = root.dividers(area(801.0, 600.0));
        assert_eq!(
            dividers,
            vec![
                Divider {
                    path: vec![],
                    dir: Dir::Right,
                    rect: Rect {
                        x: 400.0,
                        y: 0.0,
                        w: GAP,
                        h: 600.0
                    },
                },
                Divider {
                    path: vec![true],
                    dir: Dir::Down,
                    rect: Rect {
                        x: 401.0,
                        y: 299.0,
                        w: 400.0,
                        h: GAP
                    },
                },
            ]
        );
        // Los divisores caen justo en el hueco entre los rects.
        let rects = root.rects(area(801.0, 600.0), (9.0, 18.0));
        assert_eq!(rects[0].1.x + rects[0].1.w, dividers[0].rect.x);
        assert_eq!(rects[1].1.y + rects[1].1.h, dividers[1].rect.y);
        assert_eq!(rects[2].1.y, dividers[1].rect.y + GAP);
    }

    #[test]
    fn split_rect_follows_path() {
        let root = one_beside_two_over_three();
        let a = area(801.0, 600.0);
        assert_eq!(root.split_rect(a, &[]), Some(a));
        assert_eq!(
            root.split_rect(a, &[true]),
            Some(Rect {
                x: 401.0,
                y: 0.0,
                w: 400.0,
                h: 600.0
            })
        );
        assert_eq!(root.split_rect(a, &[false]), None, "el 1 es una hoja");
        assert_eq!(root.split_rect(a, &[true, true, false]), None);
        // Cada divisor cae dentro de la división de su `path`.
        for d in root.dividers(a) {
            let r = root.split_rect(a, &d.path).unwrap();
            assert!(
                d.rect.x >= r.x && d.rect.x + d.rect.w <= r.x + r.w,
                "{d:?} en {r:?}"
            );
            assert!(
                d.rect.y >= r.y && d.rect.y + d.rect.h <= r.y + r.h,
                "{d:?} en {r:?}"
            );
        }
    }

    #[test]
    fn halves_fit_needs_a_cell_on_each_side() {
        let min = (9.0, 18.0);
        // 19 px de ancho: 9 + 1 de hueco + 9.
        assert!(halves_fit(area(19.0, 18.0), Dir::Right, min));
        assert!(!halves_fit(area(18.0, 18.0), Dir::Right, min));
        assert!(halves_fit(area(9.0, 37.0), Dir::Down, min));
        assert!(!halves_fit(area(9.0, 36.0), Dir::Down, min));
        // El otro eje también cuenta: una mitad de menos de una celda de alto no sirve.
        assert!(!halves_fit(area(400.0, 10.0), Dir::Right, min));
    }

    #[test]
    fn rects_never_below_one_cell() {
        let min = (9.0, 18.0);
        // 12 divisiones a la derecha, siempre del panel más nuevo, y otras 12 de la raíz hacia abajo.
        let mut chained = Node::Leaf(0);
        let mut nested = Node::Leaf(0);
        for id in 1..=12 {
            assert!(chained.split(id - 1, Dir::Right, id));
            assert!(nested.split(0, Dir::Down, id));
        }
        for root in [&chained, &nested] {
            for a in [
                area(50.0, 20.0),
                area(1.0, 1.0),
                area(0.0, 0.0),
                area(2000.0, 1200.0),
            ] {
                let rects = root.rects(a, min);
                assert_eq!(rects.len(), 13);
                for (id, r) in &rects {
                    assert!(r.w >= min.0 && r.h >= min.1, "{id}: {r:?} en {a:?}");
                    if a.w >= min.0 && a.h >= min.1 {
                        assert!(
                            r.x >= a.x && r.x + r.w <= a.x + a.w,
                            "{id}: {r:?} sale de {a:?}"
                        );
                        assert!(
                            r.y >= a.y && r.y + r.h <= a.y + a.h,
                            "{id}: {r:?} sale de {a:?}"
                        );
                    }
                }
                let _ = root.dividers(a);
                let _ = root.neighbor(a, 6, Toward::Right);
            }
        }
    }
}
