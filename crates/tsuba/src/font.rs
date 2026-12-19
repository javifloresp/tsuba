//! El `FontSystem` propio de la app, uno solo y global.

use std::sync::{LazyLock, Mutex, PoisonError};

use cosmic_text::{
    Attrs, Buffer, Family, FamilyOwned, FontSystem, LayoutGlyph, Metrics, Shaping, SwashCache,
    fontdb,
};
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{
    Alignment, Hit, LineHeight, Paragraph as _, Shaping as TextShaping, Span, Text, Wrapping,
};
use iced::alignment::Vertical;
use iced::{Font, Pixels, Point, Size};
use ttf_parser::{RawFace, Tag};

use crate::look::{SPACE_MONO, UI_FONT_NAME, UI_SIZE};

/// Las fuentes y la caché del rasterizador van juntas: rasterizar necesita las dos a la vez, así que comparten el
/// mismo candado.
pub struct Fonts {
    pub system: FontSystem,
    pub swash: SwashCache,
}

/// Las fuentes del sistema y Space Mono, cargadas una vez. Cargarlas tarda (hasta un segundo en release), así que se
/// comparten.
///
/// Space Mono le llega a iced con `.font(..)`, no a este `FontSystem`: si el sistema no la tiene, se carga aquí con
/// `db_mut`, que no la agrega a las listas de monoespaciadas que el `FontSystem` arma al nacer, así que la rejilla no
/// la toma de respaldo. Pero se puede elegir para ella, y al volver a abrir la app sigue estando.
pub static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(|| {
    let (locale, mut db) = FontSystem::new().into_locale_and_db();
    drop_undrawable(&mut db);
    if let Some(mono) = mono_del_sistema().filter(|name| tiene(&db, name)) {
        db.set_monospace_family(mono);
    }
    // Se vuelve a armar el FontSystem para que sus listas de monoespaciadas no guarden las caras quitadas.
    let mut system = FontSystem::new_with_locale_and_db(locale, db);
    if cara(&system, UI_FONT_NAME).is_none() {
        system.db_mut().load_font_data(SPACE_MONO.to_vec());
    }
    Mutex::new(Fonts {
        system,
        swash: SwashCache::new(),
    })
});

/// La monoespaciada que eligió el sistema (`fc-match monospace`). cosmic-text pone siempre «Noto Sans Mono», que no
/// trae cursiva: sin esto, en Linux las cursivas salen derechas aunque la del sistema sí las tenga. En la Mac se queda
/// como estaba.
#[cfg(target_os = "linux")]
fn mono_del_sistema() -> Option<String> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", "monospace"])
        .output()
        .ok()?;
    let name = String::from_utf8(out.stdout).ok()?;
    (out.status.success() && !name.is_empty()).then_some(name)
}

#[cfg(not(target_os = "linux"))]
fn mono_del_sistema() -> Option<String> {
    None
}

/// Si hay alguna cara de la familia `name`.
fn tiene(db: &fontdb::Database, name: &str) -> bool {
    db.faces()
        .any(|face| face.families.iter().any(|(family, _)| family == name))
}

/// Quita las caras que swash no sabe dibujar. En macOS «GB18030 Bitmap» (NISC18030.ttf) es monoespaciada y tiene
/// los CJK, así que cosmic-text la elige primero para la monoespaciada; pero solo trae mapas de bits de Apple
/// (`bdat`), sin `head` ni contornos: el avance sale infinito y la celda queda vacía.
fn drop_undrawable(db: &mut fontdb::Database) {
    let undrawable: Vec<_> = db
        .faces()
        .map(|face| face.id)
        .filter(|&id| db.with_face_data(id, drawable) == Some(false))
        .collect();
    for id in undrawable {
        db.remove_face(id);
    }
}

/// Si la cara tiene `head` y contornos (`glyf`, `CFF `, `CFF2`) o imágenes de color (`sbix`, `CBDT`).
fn drawable(data: &[u8], index: u32) -> bool {
    let Ok(face) = RawFace::parse(data, index) else {
        return false;
    };
    let has = |tag: &[u8; 4]| face.table(Tag::from_bytes(tag)).is_some();
    has(b"head")
        && [b"glyf", b"CFF ", b"CFF2", b"sbix", b"CBDT"]
            .into_iter()
            .any(has)
}

/// El avance de Space Mono a `UI_SIZE`, en px lógicos: lo que mide cada celda de las etiquetas del marco. Se mide
/// como `Metrics::new` mide la rejilla, con el avance de la «M».
pub fn ui_advance() -> f32 {
    let mut guard = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    measure(&mut guard.system, Family::Name(UI_FONT_NAME), UI_SIZE)
}

/// El avance de la «M» de `family` a `px`, sin redondear: lo que mide cada letra de un texto de una línea en esa letra.
/// La celda de la rejilla (`Metrics::cell_w`) lo redondea a px enteros, y sumado en cien letras ese redondeo hacia
/// abajo deja fuera las últimas. Se mide una vez por familia y tamaño.
pub fn advance(family: &FamilyOwned, px: f32) -> f32 {
    static SEEN: Mutex<Vec<(FamilyOwned, u32, f32)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((.., a)) = seen
        .iter()
        .find(|(f, bits, _)| f == family && *bits == px.to_bits())
    {
        return *a;
    }
    let a = {
        let mut guard = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        measure(&mut guard.system, family.as_family(), px)
    };
    seen.push((family.clone(), px.to_bits(), a));
    a
}

/// El avance de la «M» de `family` a `px`, con el `FontSystem` de la app.
fn measure(fonts: &mut FontSystem, family: Family<'_>, px: f32) -> f32 {
    eme(fonts, family, px).map_or(px * 0.6, |m| m.w)
}

/// La «M» de `family` a `px`, como la arma cosmic-text: con su avance y la cara de la que salió.
fn eme(fonts: &mut FontSystem, family: Family<'_>, px: f32) -> Option<LayoutGlyph> {
    let mut buffer = Buffer::new(fonts, Metrics::new(px, px * 1.2));
    buffer.set_text(
        fonts,
        "M",
        &Attrs::new().family(family),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fonts, false);
    buffer
        .layout_runs()
        .next()
        .and_then(|run| run.glyphs.first().cloned())
}

/// Lo que mide a lo ancho `texto` en un renglón, en `font` a `px`: lo mide iced con sus fuentes y su forma de armar el
/// texto (`Shaping::default()`), las mismas con las que lo dibuja un `text`. Es para las letras proporcionales, como
/// Fraunces, en las que no hay un avance por celda.
pub fn ancho(texto: &str, font: Font, px: f32) -> f32 {
    Paragraph::with_text(Text {
        content: texto,
        bounds: Size::INFINITE,
        size: Pixels(px),
        line_height: LineHeight::default(),
        font,
        align_x: Alignment::Default,
        align_y: Vertical::Top,
        shaping: TextShaping::default(),
        wrapping: Wrapping::None,
    })
    .min_width()
}

/// Lo que mide a lo alto `texto` en `font` a `px`, con renglones de `renglon`, partido para caber en `room` px: lo que
/// ocupa un `text` de ese ancho con `Wrapping::WordOrGlyph`.
pub fn alto(texto: &str, font: Font, px: f32, renglon: f32, room: f32) -> f32 {
    Paragraph::with_text(Text {
        content: texto,
        bounds: Size::new(room, f32::INFINITY),
        size: Pixels(px),
        line_height: LineHeight::Absolute(renglon.into()),
        font,
        align_x: Alignment::Default,
        align_y: Vertical::Top,
        shaping: TextShaping::default(),
        wrapping: Wrapping::WordOrGlyph,
    })
    .min_height()
}

/// Lo que mide a lo alto un `rich_text` de `tramos`, como `alto`: en `font` lo que no diga otra, a `px`, con renglones
/// de `renglon`, partido para caber en `room` px.
pub fn alto_tramos<Link>(
    tramos: &[Span<'_, Link, Font>],
    font: Font,
    px: f32,
    renglon: f32,
    room: f32,
) -> f32 {
    Paragraph::with_spans(Text {
        content: tramos,
        bounds: Size::new(room, f32::INFINITY),
        size: Pixels(px),
        line_height: LineHeight::Absolute(renglon.into()),
        font,
        align_x: Alignment::Default,
        align_y: Vertical::Top,
        shaping: TextShaping::default(),
        wrapping: Wrapping::WordOrGlyph,
    })
    .min_height()
}

/// `texto` en `font` a `px`, entero si cabe en `room` px; si no, cortado con «…» donde cabe. Para las letras
/// proporcionales: se arma el renglón una vez y se busca la letra que cae en el borde (`hit_test`), sin medir prefijo
/// por prefijo. El corte se confirma midiéndolo, y si se pasa, se quita una letra más.
pub fn cortado(texto: &str, font: Font, px: f32, room: f32) -> String {
    let parrafo = |s: &str| {
        Paragraph::with_text(Text {
            content: s,
            bounds: Size::INFINITE,
            size: Pixels(px),
            line_height: LineHeight::default(),
            font,
            align_x: Alignment::Default,
            align_y: Vertical::Top,
            shaping: TextShaping::default(),
            wrapping: Wrapping::None,
        })
    };
    let entero = parrafo(texto);
    if entero.min_width() <= room {
        return texto.to_owned();
    }
    let borde = room - ancho("…", font, px);
    // El índice que da `hit_test` es en bytes, el del cursor de cosmic-text.
    let mut fin = match entero.hit_test(Point::new(borde.max(0.0), px / 2.0)) {
        Some(Hit::CharOffset(i)) => i.min(texto.len()),
        None => 0,
    };
    loop {
        while !texto.is_char_boundary(fin) {
            fin -= 1;
        }
        let con = format!("{}…", texto[..fin].trim_end());
        if fin == 0 || ancho(&con, font, px) <= room {
            return con;
        }
        fin -= 1;
    }
}

/// La familia que pidió el usuario si está instalada; si no, la monoespaciada del sistema. Devuelve un tipo con
/// dueño para no fugar memoria con un nombre `'static`; `as_family()` da la `Family` prestada.
pub fn resolve_family(fonts: &FontSystem, wanted: Option<&str>) -> FamilyOwned {
    match wanted {
        Some(name) if cara(fonts, name).is_some() => FamilyOwned::Name(name.into()),
        _ => FamilyOwned::Monospace,
    }
}

/// Una cara de la familia `name`. fontdb compara el nombre tal cual, así que aquí también.
fn cara<'a>(fonts: &'a FontSystem, name: &str) -> Option<&'a fontdb::FaceInfo> {
    fonts
        .db()
        .faces()
        .find(|face| face.families.iter().any(|(family, _)| family == name))
}

/// El nombre de la familia con que se dibuja `family`: la monoespaciada del sistema es la de la «M», que cosmic-text
/// escoge entre todas.
pub fn en_uso(fonts: &mut FontSystem, family: &FamilyOwned) -> Option<String> {
    if let FamilyOwned::Name(name) = family {
        return cara(fonts, name).and_then(nombre);
    }
    let m = eme(fonts, family.as_family(), UI_SIZE)?;
    fonts.db().face(m.font_id).and_then(nombre)
}

/// El nombre de la monoespaciada del sistema. No cambia mientras la app corre: se busca una vez, la primera que se pide
/// (`App::con`, si la rejilla va en ella), porque toma el candado de `FONTS` y arma una letra.
pub fn mono() -> Option<&'static str> {
    static MONO: LazyLock<Option<String>> = LazyLock::new(|| {
        let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        en_uso(&mut fonts.system, &FamilyOwned::Monospace)
    });
    MONO.as_deref()
}

/// El nombre de la familia de `face`: el primero, que es el de inglés si lo trae.
pub fn nombre(face: &fontdb::FaceInfo) -> Option<String> {
    face.families.first().map(|(name, _)| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undrawable_faces_are_dropped() {
        let fonts = FONTS.lock().unwrap();
        let db = fonts.system.db();
        for face in db.faces() {
            assert_eq!(
                db.with_face_data(face.id, drawable),
                Some(true),
                "{:?}",
                face.families
            );
        }
        // La que motivó el filtro, si el sistema la tiene: un archivo solo con mapas de bits de Apple.
        let bitmap = "/System/Library/Fonts/Supplemental/NISC18030.ttf";
        if let Ok(data) = std::fs::read(bitmap) {
            assert!(!drawable(&data, 0));
        }
    }

    #[test]
    fn ui_advance_is_space_mono() {
        // El avance de la «M» según la tabla `hmtx` de la misma fuente, escalado a `UI_SIZE`.
        let face = ttf_parser::Face::parse(SPACE_MONO, 0).expect("Space Mono no se pudo leer");
        let m = face.glyph_index('M').expect("Space Mono tiene «M»");
        let units = face.glyph_hor_advance(m).expect("la «M» tiene avance");
        let expected = f32::from(units) * UI_SIZE / f32::from(face.units_per_em());
        let advance = ui_advance();
        assert!(
            (advance - expected).abs() < 0.01,
            "{advance} en vez de {expected}"
        );
        // Medir dos veces no la carga dos veces ni cambia el avance.
        assert_eq!(ui_advance(), advance);
    }

    #[test]
    fn missing_family_falls_back() {
        let fonts = FONTS.lock().unwrap();
        assert_eq!(
            resolve_family(&fonts.system, Some("No Existe 123")),
            FamilyOwned::Monospace
        );
        assert_eq!(resolve_family(&fonts.system, None), FamilyOwned::Monospace);
    }

    /// Un `FontSystem` con solo `datos`, sin las del sistema.
    fn solo(datos: &[&[u8]]) -> FontSystem {
        let mut db = fontdb::Database::new();
        for data in datos {
            db.load_font_data(data.to_vec());
        }
        FontSystem::new_with_locale_and_db("es-MX".into(), db)
    }

    #[test]
    fn the_monospace_in_use_has_a_name() {
        let mut fonts = solo(&[crate::look::FRAUNCES, SPACE_MONO]);
        let mono = en_uso(&mut fonts, &FamilyOwned::Monospace);
        assert_eq!(mono.as_deref(), Some(UI_FONT_NAME));
        let fraunces = FamilyOwned::Name(crate::look::DISPLAY_FONT_NAME.into());
        let name = en_uso(&mut fonts, &fraunces);
        assert_eq!(name.as_deref(), Some(crate::look::DISPLAY_FONT_NAME));
    }

    #[test]
    fn a_deleted_font_file_falls_back() {
        // Space Mono con otro nombre del mismo largo, en un archivo que se borra después de leerlo.
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let (viejo, nuevo) = (utf16(UI_FONT_NAME), utf16("Brief Mono"));
        let mut data = SPACE_MONO.to_vec();
        while let Some(i) = data.windows(viejo.len()).position(|w| w == viejo) {
            data[i..i + viejo.len()].copy_from_slice(&nuevo);
        }
        let path = std::env::temp_dir().join(format!("tsuba-brief-{}.ttf", std::process::id()));
        std::fs::write(&path, data).unwrap();
        let mut fonts = solo(&[SPACE_MONO]);
        fonts.db_mut().load_font_file(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        let brief = resolve_family(&fonts, Some("Brief Mono"));
        assert_eq!(brief, FamilyOwned::Name("Brief Mono".into()));
        let otra = measure(&mut fonts, brief.as_family(), 20.0);
        let space = measure(&mut fonts, Family::Name(UI_FONT_NAME), 20.0);
        assert_eq!(otra, space, "la mide con la que queda");
    }

    #[test]
    fn installed_family_is_kept() {
        let fonts = FONTS.lock().unwrap();
        let name = fonts
            .system
            .db()
            .faces()
            .next()
            .expect("hay al menos una fuente")
            .families[0]
            .0
            .clone();
        assert_eq!(
            resolve_family(&fonts.system, Some(&name)),
            FamilyOwned::Name(name.as_str().into())
        );
    }
}
