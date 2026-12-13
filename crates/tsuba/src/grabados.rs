//! Los grabados del panel del proyecto (spec principal 6.6, «Qué grabado lleva cada proyecto»): quince grabados de línea,
//! una sola tinta sobre transparente, que se pintan con la del tema (`Grabado::handle_en`). Están hechos con obras de
//! dominio público del Met y con imágenes que Javier generó con Gemini (`assets/arte/FUENTES.md`). Cada proyecto lleva
//! el que se eligió en «Nombre y cara» o, en «Automático», el de su nombre (`por_nombre`), siempre el mismo.

use std::sync::OnceLock;

use iced::Color;
use iced::widget::image::Handle;
use serde::de::value::{Error as SinValor, StrDeserializer};
use serde::{Deserialize, Serialize};

use crate::caras::hash_del_nombre;
use crate::tinte::{Forma, Tenida};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grabado {
    Crisipo,
    Seneca,
    Quilon,
    Casco,
    Samurai,
    Menpo,
    Armadura,
    // Los de Javier van al final: así un `proyectos.json` ya guardado sigue nombrando el mismo grabado.
    Estoico,
    Hoplita,
    Oni,
    Ronin,
    Kabuto,
    Taisho,
    Cuernos,
    Katana,
}

/// Los quince, en el orden en que se ven en «Nombre y cara».
pub const TODOS: [Grabado; 15] = [
    Grabado::Crisipo,
    Grabado::Seneca,
    Grabado::Quilon,
    Grabado::Casco,
    Grabado::Samurai,
    Grabado::Menpo,
    Grabado::Armadura,
    Grabado::Estoico,
    Grabado::Hoplita,
    Grabado::Oni,
    Grabado::Ronin,
    Grabado::Kabuto,
    Grabado::Taisho,
    Grabado::Cuernos,
    Grabado::Katana,
];

/// De cuántos elige `por_nombre`, los primeros. Los que llegaron después se eligen a mano: con ellos, casi todos los
/// proyectos en «Automático» cambiarían de grabado.
const AUTOMATICOS: usize = 12;

/// Los PNG, en el orden de `TODOS`.
static PNGS: [&[u8]; 15] = [
    include_bytes!("../assets/arte/grabado-crisipo.png"),
    include_bytes!("../assets/arte/grabado-seneca.png"),
    include_bytes!("../assets/arte/grabado-quilon.png"),
    include_bytes!("../assets/arte/grabado-casco.png"),
    include_bytes!("../assets/arte/grabado-samurai.png"),
    include_bytes!("../assets/arte/grabado-menpo.png"),
    include_bytes!("../assets/arte/grabado-armadura.png"),
    include_bytes!("../assets/arte/grabado-estoico.png"),
    include_bytes!("../assets/arte/grabado-hoplita.png"),
    include_bytes!("../assets/arte/grabado-oni.png"),
    include_bytes!("../assets/arte/grabado-ronin.png"),
    include_bytes!("../assets/arte/grabado-kabuto.png"),
    include_bytes!("../assets/arte/grabado-taisho.png"),
    include_bytes!("../assets/arte/grabado-cuernos.png"),
    include_bytes!("../assets/arte/grabado-katana.png"),
];

/// La forma de cada uno: se decodifica una vez, la primera que se pide.
static FORMAS: [OnceLock<Forma>; TODOS.len()] = [const { OnceLock::new() }; TODOS.len()];

thread_local! {
    /// Cada uno en la última tinta en que se pidió. En el hilo de la interfaz, como el tema.
    static TENIDOS: [Tenida; TODOS.len()] = Default::default();
}

impl Grabado {
    pub fn png(self) -> &'static [u8] {
        PNGS[self as usize]
    }

    pub(crate) fn forma(self) -> &'static Forma {
        FORMAS[self as usize].get_or_init(|| Forma::de_png(self.png()))
    }

    /// El grabado en `tinta`: el mismo `Handle` en cada cuadro mientras la tinta no cambie. Con la de hueso es su PNG
    /// tal cual.
    pub fn handle_en(self, tinta: Color) -> Handle {
        TENIDOS.with(|t| t[self as usize].de_png(self.png(), tinta, || self.forma().en(tinta)))
    }

    /// A qué altura están los ojos, en fracción del alto de la imagen: el panel del proyecto la centra ahí. En la
    /// armadura, que se ve cortada, es la de su hombro; en el ronin, con la cara en la sombra del sombrero, la de donde
    /// estarían.
    pub fn ojo(self) -> f32 {
        match self {
            Grabado::Crisipo => 0.32,
            Grabado::Seneca => 0.33,
            Grabado::Quilon => 0.38,
            Grabado::Casco => 0.45,
            Grabado::Samurai => 0.25,
            Grabado::Menpo => 0.37,
            Grabado::Armadura => 0.30,
            Grabado::Estoico => 0.34,
            Grabado::Hoplita => 0.34,
            Grabado::Oni => 0.34,
            Grabado::Ronin => 0.13,
            Grabado::Kabuto => 0.44,
            Grabado::Taisho => 0.47,
            Grabado::Cuernos => 0.42,
            Grabado::Katana => 0.25,
        }
    }

    /// El ancho y el alto del PNG en px, leídos de su cabecera `IHDR`.
    pub fn tamano(self) -> (f32, f32) {
        let b = self.png();
        let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        (be(16) as f32, be(20) as f32)
    }
}

/// El grabado «automático» de un proyecto llamado `nombre`: el mismo hash que el kanji genérico
/// (`caras::kanji_generico`), módulo `AUTOMATICOS`.
pub fn por_nombre(nombre: &str) -> Grabado {
    TODOS[(hash_del_nombre(nombre) % AUTOMATICOS as u64) as usize]
}

/// El grabado que nombra un plugin (`Art::image`, `Dossier::image`), en minúsculas como los nombra la app (`"casco"`,
/// `"crisipo"`). Uno que no existe no es ninguno.
pub fn de_nombre(nombre: &str) -> Option<Grabado> {
    Grabado::deserialize(StrDeserializer::<SinValor>::new(nombre)).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::dossier::enmascarado;
    use crate::look::INK;
    use crate::tema::tests::tema;
    use crate::tinte::tests::{decodificado, rgba, solo_queda_la_ultima, tintas};

    #[test]
    fn the_engraving_takes_the_ink() {
        let tinta = tema("aztlan").tinta;
        for g in TODOS {
            let imagen = g.handle_en(tinta);
            assert_eq!(tintas(&imagen), [[0xed, 0xe0, 0xc8]], "{g:?}");
            // La forma es el alfa del PNG.
            let alfa = |px: Vec<u8>| px.into_iter().skip(3).step_by(4).collect::<Vec<u8>>();
            let ((w, h, px), (pw, ph, png)) = (rgba(&imagen), decodificado(g.png()));
            assert_eq!((w, h), (pw, ph), "{g:?}");
            assert!(alfa(px) == alfa(png), "{g:?}: cambió la forma");
        }
    }

    #[test]
    fn hueso_engraving_is_unchanged() {
        // También los px transparentes: no se ven, pero el filtro de la GPU los mezcla en las orillas.
        for g in TODOS {
            let imagen = g.handle_en(INK);
            assert!(rgba(&imagen) == decodificado(g.png()), "{g:?}");
            // Es el PNG mismo: hueso no guarda px.
            assert!(matches!(imagen, Handle::Bytes(..)), "{g:?}");
        }
    }

    #[test]
    fn an_engraving_keeps_its_handle_while_the_ink_stays() {
        let (g, aztlan) = (Grabado::Ronin, tema("aztlan").tinta);
        for de in [Grabado::handle_en, enmascarado] {
            let primera = de(g, INK);
            assert!(de(g, INK) == primera);
            let otra = de(g, aztlan);
            assert!(otra != primera);
            assert!(de(g, aztlan) == otra);
        }
        // El enmascarado no es el otro.
        assert!(g.handle_en(aztlan) != enmascarado(g, aztlan));
    }

    #[test]
    fn walking_the_themes_keeps_one_tint() {
        for de in [Grabado::handle_en, enmascarado] {
            let vistas: Vec<Handle> = (0..10)
                .map(|n| de(Grabado::Ronin, Color::from_rgb8(200 + n, 0, 0)))
                .collect();
            solo_queda_la_ultima(&vistas);
        }
    }

    #[test]
    fn por_nombre_is_stable() {
        for nombre in ["tsuba", "kiosko-api", "dotfiles", ""] {
            assert_eq!(por_nombre(nombre), por_nombre(nombre), "{nombre}");
        }
        // Como el kanji genérico: sin distinguir mayúsculas.
        assert_eq!(por_nombre("Tsuba"), por_nombre("tsuba"));
    }

    #[test]
    fn por_nombre_spreads() {
        let vistos: HashSet<Grabado> = (0..100)
            .map(|n| por_nombre(&format!("proyecto-{n}")))
            .collect();
        assert!(vistos.len() >= 8, "{vistos:?}");
        for g in [Grabado::Taisho, Grabado::Cuernos, Grabado::Katana] {
            assert!(!vistos.contains(&g), "{g:?}");
        }
    }

    #[test]
    fn every_engraving_is_a_png() {
        for g in TODOS {
            let png = g.png();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{g:?}");
            assert_eq!(&png[12..16], b"IHDR", "{g:?}");
            let (w, h) = g.tamano();
            let decoded = ::image::load_from_memory(png).expect("se decodifica");
            assert_eq!((decoded.width() as f32, decoded.height() as f32), (w, h));
        }
    }

    #[test]
    fn same_density() {
        // El acuerdo del spec principal 6.6: el alto final entre 880 y 1100 px, para que las líneas se vean igual de
        // juntas en todos.
        for g in TODOS {
            let (_, h) = g.tamano();
            assert!((880.0..=1100.0).contains(&h), "{g:?}: {h} px");
        }
    }

    #[test]
    fn it_serializes_in_lowercase() {
        assert_eq!(
            serde_json::to_string(&Grabado::Seneca).unwrap(),
            r#""seneca""#
        );
        assert_eq!(
            serde_json::from_str::<Grabado>(r#""armadura""#).unwrap(),
            Grabado::Armadura
        );
    }
}
