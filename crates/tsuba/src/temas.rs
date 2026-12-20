//! Los temas que se pueden elegir: hueso, el de fábrica; los doce que vienen dentro de la app, y los de la carpeta de
//! la persona (diseño «Los temas viajan dentro de la app»).
//!
//! La carpeta solo se lee, cada vez y sin vigilarla (T4); el archivo del tema puesto sí se mira (`ajustes::temas`). Un archivo suyo con el nombre de uno de la app gana.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use iced::Color;
use tsuba_term::Rgb;

use crate::idioma::t;
use crate::tema::{self, Paleta, Tema};

/// El nombre del tema de la app. Un `hueso.toml` de la carpeta no cuenta.
pub const HUESO: &str = "hueso";

/// Los temas que vienen dentro de la app, por nombre: el texto de su archivo (`crates/tsuba/temas`).
pub const DE_LA_APP: [(&str, &str); 12] = [
    ("apache", include_str!("../temas/apache.toml")),
    ("apple-dark", include_str!("../temas/apple-dark.toml")),
    ("apple-light", include_str!("../temas/apple-light.toml")),
    ("aztlan", include_str!("../temas/aztlan.toml")),
    ("cutlass", include_str!("../temas/cutlass.toml")),
    ("graphite", include_str!("../temas/graphite.toml")),
    ("impala", include_str!("../temas/impala.toml")),
    ("placa", include_str!("../temas/placa.toml")),
    ("sumi", include_str!("../temas/sumi.toml")),
    ("terciopelo", include_str!("../temas/terciopelo.toml")),
    ("timbre", include_str!("../temas/timbre.toml")),
    ("whittier", include_str!("../temas/whittier.toml")),
];

/// Un tema de la lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Entrada {
    pub nombre: String,
    /// Los colores de su archivo, o por qué no se pudo leer: en español y para el diagnóstico, no para la pantalla.
    pub paleta: Result<Paleta, String>,
}

impl Entrada {
    /// El tema que se pone al elegirla; `None` si no se pudo leer. Hueso es el de fábrica, no el que saldría de su
    /// paleta.
    pub fn tema(&self) -> Option<Tema> {
        if self.nombre == HUESO {
            return Some(Tema::hueso());
        }
        self.paleta.as_ref().ok().map(Tema::de)
    }
}

/// Por qué no se puso el tema guardado.
#[derive(Clone, Debug, PartialEq)]
pub enum Fallo {
    /// `[look] theme` no es texto, o está vacío.
    SinNombre,
    NoEsta(String),
    NoSeLee(String),
}

impl Fallo {
    /// Lo que se le dice a la persona, en `lang`.
    pub fn aviso(&self, lang: &str) -> String {
        match self {
            Fallo::SinNombre => t(lang, "tema-sin-nombre").to_owned(),
            Fallo::NoEsta(tema) => t(lang, "tema-no-esta").replace("{tema}", tema),
            Fallo::NoSeLee(tema) => t(lang, "tema-no-se-lee").replace("{tema}", tema),
        }
    }
}

/// La carpeta de temas de la persona: `~/.config/tsuba/themes`, junto a `tsuba.toml`.
pub fn dir() -> PathBuf {
    crate::config::config_dir().join("themes")
}

/// Hueso y luego, por nombre, los de la app y los de `dir`. Uno de `dir` con el nombre de uno de la app lo reemplaza,
/// aunque no se pueda leer. Sin carpeta, hueso y los de la app.
pub fn lista(dir: &Path) -> Vec<Entrada> {
    let mut temas: BTreeMap<String, Result<Paleta, String>> = DE_LA_APP
        .iter()
        .map(|(nombre, texto)| ((*nombre).to_owned(), tema::leer(texto)))
        .collect();
    let archivos = fs::read_dir(dir).into_iter().flatten().flatten();
    temas.extend(
        archivos
            .filter_map(|a| entrada(&a.path()))
            .map(|e| (e.nombre, e.paleta)),
    );
    let hueso = Entrada {
        nombre: HUESO.to_owned(),
        paleta: Ok(paleta_de_hueso()),
    };
    std::iter::once(hueso)
        .chain(
            temas
                .into_iter()
                .map(|(nombre, paleta)| Entrada { nombre, paleta }),
        )
        .collect()
}

/// El tema del archivo `path`; `None` si no es uno: otra extensión, oculto, algo que no es un archivo, o hueso.
fn entrada(path: &Path) -> Option<Entrada> {
    let nombre = path.file_name()?.to_str()?.strip_suffix(".toml")?;
    if nombre.is_empty() || nombre.starts_with('.') || nombre == HUESO {
        return None;
    }
    // Sigue los enlaces. Lo que no es un archivo ni se abre: leer un FIFO no termina.
    let paleta = match fs::metadata(path) {
        Ok(m) if !m.is_file() => return None,
        Ok(_) => fs::read_to_string(path)
            .map_err(|err| err.to_string())
            .and_then(|texto| tema::leer(&texto)),
        Err(err) => Err(err.to_string()),
    };
    Some(Entrada {
        nombre: nombre.to_owned(),
        paleta,
    })
}

/// Los colores de la rejilla de hueso, como si vinieran de un archivo.
fn paleta_de_hueso() -> Paleta {
    let r = Tema::hueso().rejilla;
    let color = |[r, g, b]: Rgb| Color::from_rgb8(r, g, b);
    Paleta {
        fondo: color(r.bg),
        tinta: color(r.fg),
        cursor: Some(color(r.cursor)),
        cursor_texto: Some(color(r.cursor_text)),
        seleccion_fondo: Some(color(r.selection_bg)),
        seleccion_tinta: Some(color(r.selection_fg)),
        normal: std::array::from_fn(|i| Some(color(r.ansi[i]))),
        brillante: std::array::from_fn(|i| Some(color(r.ansi[i + 8]))),
    }
}

/// El tema `nombre` (`[look] theme`) de los de `dir`; `None` es el de fábrica. Si no se puede poner, el detalle sale en
/// stderr.
pub fn elegido(nombre: Option<&str>, dir: &Path) -> Result<Option<Tema>, Fallo> {
    let Some(nombre) = nombre.filter(|&n| n != HUESO) else {
        return Ok(None);
    };
    if nombre.is_empty() {
        eprintln!("tsuba: look.theme no es el nombre de un tema");
        return Err(Fallo::SinNombre);
    }
    let Some(entrada) = lista(dir).into_iter().find(|e| e.nombre == nombre) else {
        eprintln!("tsuba: el tema «{nombre}» no está en {}", dir.display());
        return Err(Fallo::NoEsta(nombre.to_owned()));
    };
    if let Err(err) = &entrada.paleta {
        eprintln!("tsuba: el tema «{nombre}» no se pudo leer: {err}");
        return Err(Fallo::NoSeLee(nombre.to_owned()));
    }
    Ok(entrada.tema())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use super::*;

    /// Una carpeta temporal con estos archivos.
    pub(crate) fn carpeta(name: &str, archivos: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-temas-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (archivo, texto) in archivos {
            fs::write(dir.join(archivo), texto).unwrap();
        }
        dir
    }

    pub(crate) const AZTLAN: &str =
        "[colors.primary]\nbackground = '#1b1612'\nforeground = '#ede0c8'\n";
    const TIMBRE: &str = "[colors.primary]\nbackground = '#fdf8d8'\nforeground = '#232429'\n";
    pub(crate) const SIN_PRIMARY: &str = "[colors.normal]\nred = '#d9573b'\n";

    fn nombres(lista: &[Entrada]) -> Vec<&str> {
        lista.iter().map(|e| e.nombre.as_str()).collect()
    }

    /// Los de la app, en orden.
    const LOS_12: [&str; 12] = [
        "apache",
        "apple-dark",
        "apple-light",
        "aztlan",
        "cutlass",
        "graphite",
        "impala",
        "placa",
        "sumi",
        "terciopelo",
        "timbre",
        "whittier",
    ];

    /// Hueso y luego `nombres`, en ese orden.
    fn con_hueso<'a>(nombres: &[&'a str]) -> Vec<&'a str> {
        std::iter::once(HUESO)
            .chain(nombres.iter().copied())
            .collect()
    }

    #[test]
    fn the_app_brings_its_twelve() {
        let lista = lista(Path::new("/no/existe"));
        assert_eq!(nombres(&lista), con_hueso(&LOS_12));
        assert!(
            lista.iter().all(|e| e.paleta.is_ok()),
            "todos se leen: {lista:?}"
        );
    }

    #[test]
    fn the_apps_themes_keep_their_colors() {
        let mut vistos = 0;
        for (nombre, texto) in DE_LA_APP {
            if !crate::tema::tests::TEMAS.iter().any(|t| t.0 == nombre) {
                continue;
            }
            let paleta = crate::tema::leer(texto).expect(nombre);
            assert_eq!(
                Tema::de(&paleta),
                crate::tema::tests::tema(nombre),
                "{nombre}"
            );
            vistos += 1;
        }
        assert_eq!(vistos, 12, "los doce están en la tabla de los colores");
    }

    #[test]
    fn lists_the_apps_and_the_folders_with_hueso_first() {
        let dir = carpeta(
            "lista",
            &[
                ("babel.toml", TIMBRE),
                ("zocalo.toml", AZTLAN),
                // El de la app gana.
                ("hueso.toml", TIMBRE),
                // Lo que no es un tema.
                (".oculto.toml", AZTLAN),
                ("notas.txt", AZTLAN),
                ("aztlan.toml.bak", AZTLAN),
            ],
        );
        fs::create_dir(dir.join("carpeta.toml")).unwrap();
        let lista = lista(&dir);
        let mut esperada = LOS_12.to_vec();
        esperada.extend(["babel", "zocalo"]);
        esperada.sort();
        assert_eq!(nombres(&lista), con_hueso(&esperada));
        assert_eq!(lista[0].tema(), Some(Tema::hueso()), "el de la app");
        for e in &lista[1..] {
            let paleta = e.paleta.as_ref().expect("se lee");
            assert_eq!(e.tema(), Some(Tema::de(paleta)), "{}", e.nombre);
        }
        // La paleta de hueso es la de su rejilla.
        let hueso = lista[0].paleta.as_ref().expect("hueso");
        assert_eq!(Tema::de(hueso).rejilla.ansi, Tema::hueso().rejilla.ansi);
        assert_eq!(hueso.fondo, Tema::hueso().fondo);
        assert_eq!(hueso.tinta, Tema::hueso().tinta);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_user_file_replaces_the_apps_by_name() {
        let timbre = crate::tema::leer(TIMBRE).unwrap();
        let dir = carpeta("reemplaza", &[("aztlan.toml", TIMBRE)]);
        let lista_ = lista(&dir);
        assert_eq!(nombres(&lista_), con_hueso(&LOS_12), "no se repite");
        let aztlan = lista_.iter().find(|e| e.nombre == "aztlan").unwrap();
        assert_eq!(aztlan.paleta, Ok(timbre));
        // Aunque esté roto.
        fs::write(dir.join("aztlan.toml"), SIN_PRIMARY).unwrap();
        let lista_ = lista(&dir);
        assert_eq!(nombres(&lista_), con_hueso(&LOS_12));
        let aztlan = lista_.iter().find(|e| e.nombre == "aztlan").unwrap();
        assert!(aztlan.paleta.is_err());
        assert_eq!(
            elegido(Some("aztlan"), &dir),
            Err(Fallo::NoSeLee("aztlan".to_owned()))
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_user_file_adds_to_the_list() {
        let dir = carpeta("suma", &[("babel.toml", AZTLAN)]);
        let lista = lista(&dir);
        assert_eq!(lista.len(), 14);
        let mut esperada = LOS_12.to_vec();
        esperada.push("babel");
        esperada.sort();
        assert_eq!(nombres(&lista), con_hueso(&esperada));
        let babel = lista.iter().find(|e| e.nombre == "babel").unwrap();
        assert_eq!(babel.paleta, crate::tema::leer(AZTLAN));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_user_file_does_not_hide_the_apps() {
        let dir = carpeta("no-tapa", &[("roto.toml", "[colors")]);
        let lista = lista(&dir);
        let roto = lista.iter().find(|e| e.nombre == "roto").unwrap();
        assert!(roto.paleta.is_err());
        let sanos: Vec<&str> = lista
            .iter()
            .filter(|e| e.paleta.is_ok())
            .map(|e| e.nombre.as_str())
            .collect();
        assert_eq!(sanos, con_hueso(&LOS_12));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_theme_cannot_be_chosen() {
        let dir = carpeta(
            "roto",
            &[
                ("aztlan.toml", AZTLAN),
                ("no-toml.toml", "[colors"),
                ("sin-primary.toml", SIN_PRIMARY),
            ],
        );
        // Un enlace a un tema cuenta como el tema; uno que no lleva a nada, como uno que no se lee.
        std::os::unix::fs::symlink(dir.join("aztlan.toml"), dir.join("enlace.toml")).unwrap();
        std::os::unix::fs::symlink(dir.join("nada"), dir.join("perdido.toml")).unwrap();
        fs::write(dir.join("binario.toml"), [0xff, 0xfe]).unwrap();
        let lista = lista(&dir);
        let rotos: Vec<_> = lista
            .iter()
            .filter(|e| e.paleta.is_err())
            .map(|e| e.nombre.as_str())
            .collect();
        assert_eq!(rotos, ["binario", "no-toml", "perdido", "sin-primary"]);
        // Hueso, los doce de la app (aztlan es el de la carpeta), el enlace y los cuatro rotos.
        assert_eq!(lista.len(), 1 + 12 + 1 + 4);
        assert!(
            lista.iter().all(|e| e.tema().is_some() == e.paleta.is_ok()),
            "uno roto no tiene tema que poner"
        );
        for roto in rotos {
            assert_eq!(
                elegido(Some(roto), &dir),
                Err(Fallo::NoSeLee(roto.to_owned()))
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_saved_theme_is_found_by_name() {
        let dir = carpeta(
            "elegido",
            &[("aztlan.toml", AZTLAN), ("hueso.toml", TIMBRE)],
        );
        let aztlan = Tema::de(&crate::tema::leer(AZTLAN).unwrap());
        assert_eq!(elegido(Some("aztlan"), &dir), Ok(Some(aztlan)));
        // Sin tema, o con hueso, el de fábrica.
        assert_eq!(elegido(None, &dir), Ok(None));
        assert_eq!(elegido(Some("hueso"), &dir), Ok(None));
        // Un nombre no es una ruta.
        for nada in ["nada", "aztlan.toml", "./aztlan", "../elegido/aztlan"] {
            assert_eq!(
                elegido(Some(nada), &dir),
                Err(Fallo::NoEsta(nada.to_owned()))
            );
        }
        assert_eq!(elegido(Some(""), &dir), Err(Fallo::SinNombre));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_folder_is_tsubas() {
        let dir = dir();
        assert!(dir.ends_with("tsuba/themes"), "{}", dir.display());
        assert!(
            !dir.to_string_lossy().contains("raccoon"),
            "{}",
            dir.display()
        );
        // La misma base que `tsuba.toml`: `$XDG_CONFIG_HOME` si es una ruta absoluta; si no, `~/.config`.
        let casa = Some(std::ffi::OsStr::new("/casa"));
        let base =
            |xdg: Option<&str>| crate::config::config_dir_de(xdg.map(std::ffi::OsStr::new), casa);
        assert_eq!(
            base(Some("/xdg")).join("themes"),
            Path::new("/xdg/tsuba/themes")
        );
        for otra in [None, Some(""), Some("relativa")] {
            assert_eq!(
                base(otra).join("themes"),
                Path::new("/casa/.config/tsuba/themes"),
                "{otra:?}"
            );
        }
        assert_eq!(
            crate::config::config_path().parent(),
            Some(crate::config::config_dir().as_path())
        );
    }
}
