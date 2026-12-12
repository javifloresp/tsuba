//! Teñir con la tinta del tema lo que es una forma: las caras (`caras.rs`) y los grabados (`grabados.rs` y, con su
//! máscara, `dossier::enmascarado`). La forma es el alfa de cada pixel; el color se lo pone el hilo de la interfaz al
//! dibujarla.

use std::sync::{Mutex, PoisonError};

use iced::Color;
use iced::widget::image::Handle;

use crate::tema::Tema;

/// La imagen de una forma ya teñida, con su color: solo la última (T10).
#[derive(Debug, Default)]
pub struct Tenida(Mutex<Option<(Color, Handle)>>);

impl Tenida {
    /// La imagen en `color`: la guardada si ya es de ese color, porque una nueva se volvería a subir; si no, la que da
    /// `tenir`, que toma su lugar.
    pub fn en(&self, color: Color, tenir: impl FnOnce() -> Handle) -> Handle {
        let mut guardada = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((de, imagen)) = &*guardada
            && *de == color
        {
            return imagen.clone();
        }
        let imagen = tenir();
        *guardada = Some((color, imagen.clone()));
        imagen
    }

    /// Como `en`, para lo que sale de `png`, que ya viene en la tinta de hueso: con ella es el PNG tal cual, sin teñir
    /// ni guardar sus px.
    pub fn de_png(
        &self,
        png: &'static [u8],
        tinta: Color,
        tenir: impl FnOnce() -> Handle,
    ) -> Handle {
        self.en(tinta, || {
            if tinta == Tema::hueso().tinta {
                Handle::from_bytes(png)
            } else {
                tenir()
            }
        })
    }
}

/// La imagen de `w` × `h` con el alfa `alfa`, en `color`. Los px transparentes van en negro o, si `llena`, también en
/// `color` (`Forma::llena`).
pub fn tenir(w: u32, h: u32, alfa: &[u8], color: Color, llena: bool) -> Handle {
    let [r, g, b, _] = color.into_rgba8();
    let vacio = if llena { [r, g, b, 0] } else { [0; 4] };
    let px: Vec<u8> = alfa
        .iter()
        .flat_map(|&a| if a == 0 { vacio } else { [r, g, b, a] })
        .collect();
    Handle::from_rgba(w, h, px)
}

/// La forma de un PNG de una sola tinta.
pub struct Forma {
    w: u32,
    h: u32,
    alfa: Vec<u8>,
    /// Si el PNG trae la tinta también en sus px transparentes, en vez de negro. No se ven, pero el filtro de la GPU
    /// los mezcla en la orilla de cada línea.
    llena: bool,
}

impl Forma {
    /// La de `png`, que viene en el binario: las pruebas los decodifican todos.
    pub fn de_png(png: &[u8]) -> Forma {
        let rgba = ::image::load_from_memory(png)
            .expect("un PNG del binario")
            .to_rgba8();
        Forma {
            w: rgba.width(),
            h: rgba.height(),
            alfa: rgba.pixels().map(|p| p[3]).collect(),
            llena: rgba.pixels().any(|p| p[3] == 0 && p.0 != [0; 4]),
        }
    }

    /// La misma con su alfa multiplicado por `mascara`, que va en fracciones del ancho y del alto.
    pub fn con_mascara(&self, mascara: fn(f32, f32) -> f32) -> Forma {
        let (w, h) = (self.w as f32, self.h as f32);
        let alfa = self
            .alfa
            .iter()
            .enumerate()
            .map(|(i, &a)| {
                let (x, y) = (i as u32 % self.w, i as u32 / self.w);
                let m = mascara((x as f32 + 0.5) / w, (y as f32 + 0.5) / h);
                (f32::from(a) * m).round() as u8
            })
            .collect();
        Forma { alfa, ..*self }
    }

    /// Su imagen en `tinta`: una nueva cada vez (`Tenida` la guarda).
    pub fn en(&self, tinta: Color) -> Handle {
        tenir(self.w, self.h, &self.alfa, tinta, self.llena)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::widget::image::Handle;

    /// El ancho, el alto y los px RGBA de `imagen`, teñida o un PNG tal cual.
    pub(crate) fn rgba(imagen: &Handle) -> (u32, u32, Vec<u8>) {
        match imagen {
            Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } => (*width, *height, pixels.to_vec()),
            Handle::Bytes(_, png) => decodificado(png),
            otra => panic!("sin px: {otra:?}"),
        }
    }

    /// El ancho, el alto y los px RGBA de `png`.
    pub(crate) fn decodificado(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let rgba = ::image::load_from_memory(png)
            .expect("se decodifica")
            .to_rgba8();
        (rgba.width(), rgba.height(), rgba.into_raw())
    }

    /// Los colores que se ven en una imagen, sin repetir.
    pub(crate) fn tintas(imagen: &Handle) -> Vec<[u8; 3]> {
        let mut vistas = Vec::new();
        for p in rgba(imagen).2.chunks_exact(4).filter(|p| p[3] != 0) {
            if !vistas.contains(&[p[0], p[1], p[2]]) {
                vistas.push([p[0], p[1], p[2]]);
            }
        }
        vistas
    }

    /// De `vistas`, las imágenes de una misma forma en el orden en que se tiñó, solo la última sigue guardada: los px
    /// de las demás son nada más de `vistas`.
    pub(crate) fn solo_queda_la_ultima(vistas: &[Handle]) {
        let sostenidas: Vec<bool> = vistas
            .iter()
            .map(|v| match v {
                Handle::Rgba { pixels, .. } => !pixels.is_unique(),
                otra => panic!("no es RGBA: {otra:?}"),
            })
            .collect();
        let (ultima, anteriores) = sostenidas.split_last().expect("alguna");
        assert!(*ultima);
        assert!(anteriores.iter().all(|s| !s), "{sostenidas:?}");
    }
}
