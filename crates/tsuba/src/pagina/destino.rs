//! Lo de una página que no sabe de la app: a dónde va, en qué va y hasta dónde puede. Lo usan `nativa.rs` y su prueba, que
//! corre en otro programa (`tests/webkit.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A dónde va una página.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destino {
    Web(String),
    /// Un archivo, con su ruta ya resuelta, y la carpeta que puede leer (`lectura`).
    Archivo {
        archivo: PathBuf,
        carpeta: PathBuf,
    },
    /// Un archivo que no puede leer ningún otro: se le da a WebKit lo que dice y no dónde está. Con permiso para un solo
    /// archivo, WebKit lee igual toda su carpeta (`tests/webkit.rs` lo cuida).
    Suelto {
        archivo: PathBuf,
        dice: Arc<[u8]>,
    },
}

/// Lo que se puede hacer con una página desde el menú Edición.
#[derive(Clone, Copy, Debug)]
pub enum Edicion {
    Copiar,
    Pegar,
    Seleccionar,
}

/// En qué va una página, según WebKit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Estado {
    pub url: String,
    /// La ruta, si es un archivo.
    pub archivo: Option<PathBuf>,
    pub atras: bool,
    pub adelante: bool,
    pub cargando: bool,
}

/// Lo que le pasa a una página fuera del ciclo de Iced.
// Solo lo dice WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug)]
pub enum Suceso {
    /// Ganó o perdió el foco de la ventana.
    Foco(bool),
    /// Empezó a cargar, llegó o terminó.
    Cambio,
    /// No cargó, y por qué; `None` si se cayó el proceso de la página.
    Fallo(Option<String>),
}

/// Si un enlace puede llevar a `url`. `en_archivo`: la página es un archivo, o se vuelve a uno por la historia.
/// `principal`: cambia la página entera y no un marco suyo.
// Solo la usa WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn permite(url: &str, en_archivo: bool, principal: bool) -> bool {
    let esquema = url.split(':').next().unwrap_or_default();
    match esquema.to_ascii_lowercase().as_str() {
        "http" | "https" | "about" => true,
        "file" => en_archivo,
        // Lo que una página arma para sus propios marcos.
        "data" | "blob" => !principal,
        _ => false,
    }
}

/// La carpeta que puede leer la página de `archivo`: la suya. Ninguna si ahí dentro está la casa de la persona (`~`,
/// `/Users`, `/`) o si no se sabe cuál es. Las dos rutas van ya resueltas.
pub fn lectura<'a>(archivo: &'a Path, home: Option<&Path>) -> Option<&'a Path> {
    let home = home?;
    archivo.parent().filter(|dir| !home.starts_with(dir))
}

/// El destino de un archivo que existe. Lee el disco: se llama fuera del hilo de la interfaz.
pub fn de_archivo(ruta: &Path, home: Option<&Path>) -> Option<Destino> {
    let archivo = ruta.canonicalize().ok().filter(|a| a.is_file())?;
    let home = home.and_then(|h| h.canonicalize().ok());
    Some(match lectura(&archivo, home.as_deref()) {
        Some(carpeta) => Destino::Archivo {
            carpeta: carpeta.to_owned(),
            archivo,
        },
        None => Destino::Suelto {
            dice: std::fs::read(&archivo).ok()?.into(),
            archivo,
        },
    })
}
