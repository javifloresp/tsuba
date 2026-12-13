//! Lo de una página que no sabe de la app: a dónde va, en qué va y hasta dónde puede. Lo usan `nativa.rs` y su prueba, que
//! corre en otro programa (`tests/webkit.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::nativa::una_forma;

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
}

impl Estado {
    /// Si la página está en `destino`, o en algo a lo que se llega desde él: otro archivo de los suyos, u otro lado de la
    /// web.
    pub fn es_de(&self, destino: &Destino) -> bool {
        match destino {
            Destino::Archivo { carpeta, .. } => {
                let archivo = self.archivo.as_deref();
                archivo.is_some_and(|a| una_forma(a).starts_with(una_forma(carpeta)))
            }
            Destino::Suelto { .. } => self.url.starts_with("about:"),
            Destino::Web(_) => self.url.starts_with("http"),
        }
    }
}

/// Lo que le pasa a una página fuera del ciclo de Iced.
// Solo lo dice WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug)]
pub enum Suceso {
    /// Ganó o perdió el foco de la ventana.
    Foco(bool),
    /// Empezó a ir a otro lado, o llegó: lo que haya fallado antes ya no cuenta.
    Navega,
    /// Cambió algo de su estado: terminó, o cambió su dirección sin navegar (`pushState`).
    Cambio,
    Fallo(Falla),
}

/// Lo que no cargó. No es siempre lo que abrió la app: también un enlace de la página.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Falla {
    pub motivo: Motivo,
    /// Su dirección; vacía si no se sabe.
    pub url: String,
    /// Su ruta, si es un archivo.
    pub archivo: Option<PathBuf>,
}

/// Por qué no hay página, en palabras de todos los días (`clave`).
// Solo lo dice WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motivo {
    NadieEscucha,
    NoExiste,
    SinInternet,
    Tardo,
    SeCorto,
    Insegura,
    SinArchivo,
    /// Un enlace de un archivo a otro fuera de su carpeta: no se sabe cuál.
    Fuera,
    SeCerro,
    Otro,
}

impl Motivo {
    /// El de un error de `NSURLErrorDomain` (NSURLError.h).
    // Solo lo usa WebKit, en la Mac.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn de_codigo(codigo: isize) -> Motivo {
        match codigo {
            -1004 => Motivo::NadieEscucha,
            // El nombre no está, o no hay quien lo resuelva.
            -1003 | -1006 => Motivo::NoExiste,
            -1009 => Motivo::SinInternet,
            -1001 => Motivo::Tardo,
            -1005 => Motivo::SeCorto,
            // Los certificados, y un sitio sin cifrar que macOS no deja abrir.
            -1206..=-1200 | -1022 => Motivo::Insegura,
            -1102..=-1100 => Motivo::SinArchivo,
            _ => Motivo::Otro,
        }
    }

    /// Su texto en el catálogo (`idioma.rs`).
    pub fn clave(self) -> &'static str {
        match self {
            Motivo::NadieEscucha => "pagina-nadie-escucha",
            Motivo::NoExiste => "pagina-sin-sitio",
            Motivo::SinInternet => "pagina-sin-internet",
            Motivo::Tardo => "pagina-tardo",
            Motivo::SeCorto => "pagina-se-corto",
            Motivo::Insegura => "pagina-insegura",
            Motivo::SinArchivo => "pagina-sin-archivo",
            Motivo::Fuera => "pagina-fuera",
            Motivo::SeCerro => "pagina-se-cerro",
            Motivo::Otro => "pagina-no-se-pudo",
        }
    }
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
