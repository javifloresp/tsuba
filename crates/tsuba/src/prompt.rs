//! El prompt de la shell sigue al tema, como en Raccoon: con el molde de oh-my-posh de la persona y la paleta del tema se
//! escribe `<estado>/prompt.omp.json`. La shell lo usa si su `.zshrc` lo pide, y oh-my-posh lo lee en cada prompt, así que
//! las terminales abiertas cambian con el siguiente Enter.

use std::fs;
use std::io;
use std::path::Path;

use iced::Color;
use serde_json::{Map, Value};
use tsuba_term::Rgb;

use crate::look::sobre;
use crate::tema::Tema;

/// El molde, junto a la carpeta de temas, y lo que se escribe, en la de estado. Se llaman igual.
pub const ARCHIVO: &str = "prompt.omp.json";

/// Escribe en `destino` el molde con la paleta de `t`. Sin molde no hace nada: esa persona no lleva el prompt así.
pub fn escribir(molde: &Path, destino: &Path, t: &Tema) -> io::Result<()> {
    let molde = match fs::read_to_string(molde) {
        Ok(molde) => molde,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let texto = con_paleta(&molde, t)?;
    if let Some(dir) = destino.parent() {
        fs::create_dir_all(dir)?;
    }
    // Junto y luego renombrado: un prompt que se dibuja a la vez nunca lee medio archivo.
    let tmp = destino.with_extension("json.tmp");
    fs::write(&tmp, texto)?;
    fs::rename(&tmp, destino)
}

/// El molde, que nombra sus colores como `p:nombre`, con los del tema en su `palette`. Los nombres son los de Raccoon
/// (`promptPalette`), para que un mismo molde sirva en las dos; los otros que traiga se quedan.
fn con_paleta(molde: &str, t: &Tema) -> io::Result<String> {
    let mut config: Map<String, Value> = serde_json::from_str(molde)?;
    let [_, red, green, yellow, blue, magenta, cyan, ..] = t.rejilla.ansi;
    let de = |[r, g, b]: Rgb| Color::from_rgb8(r, g, b);
    let (texto, fondo) = (de(t.rejilla.fg), de(t.rejilla.bg));
    let paleta = config
        .entry("palette")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "`palette` no es un objeto"))?;
    for (nombre, color) in [
        ("text", texto),
        ("ground", fondo),
        ("surface", sobre(texto, 0.2, fondo)),
        ("muted", sobre(fondo, 0.35, texto)),
        // El acento de Raccoon es el cursor, que trae con qué color se escribe encima.
        ("accent", de(t.rejilla.cursor)),
        ("accentText", de(t.rejilla.cursor_text)),
        ("red", de(red)),
        ("green", de(green)),
        ("yellow", de(yellow)),
        ("blue", de(blue)),
        ("magenta", de(magenta)),
        ("cyan", de(cyan)),
    ] {
        let [r, g, b, _] = color.into_rgba8();
        paleta.insert(nombre.into(), format!("#{r:02X}{g:02X}{b:02X}").into());
    }
    Ok(serde_json::to_string_pretty(&config)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proyecto::tests::TempDir;
    use crate::tema::tests::tema;

    const MOLDE: &str = r##"{
        "version": 3,
        "palette": { "accent": "#FF2D46", "mio": "#123456" },
        "blocks": [{ "type": "prompt", "newline": true }]
    }"##;

    #[test]
    fn the_prompt_wears_the_theme() {
        let hueso: Value =
            serde_json::from_str(&con_paleta(MOLDE, &Tema::hueso()).unwrap()).unwrap();
        // Los mismos que da Raccoon con hueso.
        for (nombre, color) in [
            ("text", "#CDC4BA"),
            ("ground", "#000000"),
            ("surface", "#292725"),
            ("muted", "#857F79"),
            ("accent", "#CE5E32"),
            ("accentText", "#000000"),
            ("green", "#8C9A6E"),
            // Uno que el tema no da se queda.
            ("mio", "#123456"),
        ] {
            assert_eq!(hueso["palette"][nombre], color, "{nombre}");
        }
        // Y lo demás del molde, también el renglón en blanco.
        assert_eq!(hueso["blocks"][0]["newline"], true);
        let aztlan = con_paleta(MOLDE, &tema("aztlan")).unwrap();
        assert!(!aztlan.contains("#CE5E32"), "{aztlan}");
        for roto in ["no es json", r#"{ "palette": 3 }"#] {
            assert!(con_paleta(roto, &Tema::hueso()).is_err(), "{roto}");
        }
    }

    #[test]
    fn without_a_layout_nothing_is_written() {
        let tmp = TempDir::new();
        let dir = tmp.dir("prompt");
        let (molde, destino) = (dir.join(ARCHIVO), dir.join("estado").join(ARCHIVO));
        escribir(&molde, &destino, &Tema::hueso()).unwrap();
        assert!(!destino.exists());
        fs::write(&molde, MOLDE).unwrap();
        escribir(&molde, &destino, &Tema::hueso()).unwrap();
        assert!(fs::read_to_string(&destino).unwrap().contains("#CE5E32"));
        // Un molde que se rompió no toca lo que ya había.
        fs::write(&molde, "{").unwrap();
        assert!(escribir(&molde, &destino, &tema("aztlan")).is_err());
        assert!(fs::read_to_string(&destino).unwrap().contains("#CE5E32"));
    }
}
