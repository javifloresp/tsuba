//! Lo de una página que no sabe de la app: a dónde va, en qué va y hasta dónde puede. Lo usan `nativa.rs` y su prueba, que
//! corre en otro programa (`tests/webkit.rs`).

use std::path::{Path, PathBuf};
use std::pin::Pin;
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
    /// Empezó a ir a otro lado: lo que haya fallado antes ya no cuenta. Puede que no llegue. `pedida`, como en `Termina`.
    Navega { pedida: bool },
    /// Llegó: ya se ve.
    Llega,
    /// Cambió algo de su estado: terminó, o cambió su dirección sin navegar (`pushState`).
    Cambio,
    /// Terminó de cargar. `pedida`: es lo último que abrió la app, y no una navegación de la página o de la persona.
    Termina { pedida: bool },
    /// No cargó; `pedida`, como en `Termina`.
    Fallo { falla: Falla, pedida: bool },
}

/// Lo que un agente pide ver de una página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mira {
    Captura,
    Texto,
    Consola,
}

/// Lo que se vio.
// Solo lo enseña WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, PartialEq, Eq)]
pub enum Visto {
    /// Un PNG de lo que se ve.
    Captura(Arc<[u8]>),
    /// Lo que se lee, y si había más.
    Texto(String, bool),
}

/// Lo que va a enseñar una página, y dónde estaba al enseñarlo.
pub type Enseña = Pin<Box<dyn Future<Output = Option<(String, Visto)>> + Send>>;

/// Sin lo que dice: es de la página, y los registros no son su lugar.
impl std::fmt::Debug for Visto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Visto::Captura(_) => "Captura",
            Visto::Texto(..) => "Texto",
        })
    }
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

/// Si una tecla escribe en la página, por lo que da sin modificadores (`letra`): no las de recorrerla (flechas, avance de
/// página, inicio y fin, Tab, Esc y las de función) ni las de ⌘, que son atajos, salvo ⌘ y borrar. Borrar sí escribe. En
/// un campo, `escribe.js` cuenta también las de función: del lado de la persona, el error es seguro.
// Solo la usa WebKit, en la Mac.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn tecla_escribe(letra: &str, cmd: bool) -> bool {
    const SUPRIMIR: char = '\u{f728}';
    let recorre = |c: char| {
        matches!(c, '\t' | '\u{19}' | '\u{1b}')
            || (c != SUPRIMIR && ('\u{f700}'..='\u{f8ff}').contains(&c))
    };
    !cmd && !letra.is_empty() && !letra.chars().any(recorre)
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

/// El sitio de una dirección web, sin su puerto ni lo que va antes de una `@`, en minúsculas.
pub fn sitio(url: &str) -> Option<String> {
    let resto = ["http://", "https://"]
        .iter()
        .find_map(|esquema| {
            url.get(..esquema.len())
                .filter(|e| e.eq_ignore_ascii_case(esquema))
        })
        .map(|esquema| &url[esquema.len()..])?;
    let fin = resto.find(['/', '?', '#', '\\']).unwrap_or(resto.len());
    let autoridad = resto[..fin].rsplit('@').next()?;
    // Una dirección IPv6 va entre corchetes y lleva dos puntos adentro.
    let nombre = match autoridad.rfind(']') {
        Some(fin) => &autoridad[..=fin],
        None => autoridad.split(':').next()?,
    };
    (!nombre.is_empty()).then(|| nombre.to_ascii_lowercase())
}

/// Si lo que está en `url` es de esta Mac: un archivo, lo que la app le da suelto, o un servidor suyo.
pub fn es_de_aqui(url: &str) -> bool {
    match sitio(url) {
        Some(sitio) => matches!(sitio.as_str(), "localhost" | "127.0.0.1" | "[::1]"),
        None => url.starts_with("file:") || url == "about:blank",
    }
}

/// Qué puede ver un agente de una página. Vive lo que sus cookies (`Web`), porque de ellas se trata: donde la persona entró
/// a un sitio, hasta un archivo de esta Mac puede enseñarlo en un marco.
#[derive(Debug, Default)]
pub struct Permiso {
    /// Los sitios que abrió un agente.
    sitios: Vec<String>,
    /// Si falta saber a qué sitio lo llevó el último que abrió: x.dev puede mandar a otro. Solo vale para esa carga: se
    /// desarma si no carga, si llega otra navegación, o si la persona teclea o abre algo.
    aterriza: bool,
    /// Se vio un sitio que no abrió un agente, la persona escribió en uno, o abrió uno desde la app: es de ella, y ya no deja
    /// de serlo.
    de_la_persona: bool,
    /// Dónde está la página que se ve.
    url: String,
}

impl Permiso {
    /// Un agente abre `url`.
    pub fn la_abre_un_agente(&mut self, url: &str) {
        if let Some(sitio) = sin_www(url).filter(|_| !es_de_aqui(url)) {
            self.sitios.push(sitio);
            self.aterriza = true;
        }
    }

    /// Lo que venía no es lo que abrió el agente: no cargó, o la página o la persona fueron a otro lado.
    // Solo lo dice WebKit, en la Mac.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn desarma(&mut self) {
        self.aterriza = false;
    }

    /// La persona abre `destino` desde la app: si es de fuera de esta Mac, la página es suya.
    pub fn la_abre_la_persona(&mut self, destino: &Destino) {
        self.aterriza = false;
        self.de_la_persona |= matches!(destino, Destino::Web(url) if !es_de_aqui(url));
    }

    /// La página llegó a `url`.
    // Solo lo dice WebKit, en la Mac.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn llega(&mut self, url: &str) {
        url.clone_into(&mut self.url);
        // Solo en la primera llegada, sea a donde sea: después, quien va a otro lado es la persona.
        let aterriza = std::mem::take(&mut self.aterriza);
        let Some(sitio) = sin_www(url).filter(|_| !es_de_aqui(url)) else {
            self.de_la_persona |= !es_de_aqui(url);
            return;
        };
        if self.sitios.contains(&sitio) {
            return;
        }
        if aterriza {
            self.sitios.push(sitio);
        } else {
            self.de_la_persona = true;
        }
    }

    /// La persona escribió en la página, o en el marco suyo que está en `url`. Si el agente abría algo, a donde llegue ya
    /// puede ser por lo que ella hizo.
    // Solo lo dice WebKit, en la Mac.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn escribio(&mut self, url: &str) {
        self.aterriza = false;
        self.de_la_persona |= !es_de_aqui(url);
    }

    pub fn es_de_la_persona(&self) -> bool {
        self.de_la_persona
    }

    /// Si lo que se ve lo abrió ella y no es de esta Mac: un agente no se la cambia por otra.
    pub fn la_lee_la_persona(&self) -> bool {
        self.de_la_persona && !self.url.is_empty() && !es_de_aqui(&self.url)
    }

    /// Si un agente puede ver lo que enseñó una página que estaba en `url`.
    pub fn deja_ver(&self, url: &str) -> bool {
        let del_agente = sin_www(url).is_some_and(|s| self.sitios.contains(&s));
        !self.de_la_persona && (es_de_aqui(url) || del_agente)
    }
}

fn sin_www(url: &str) -> Option<String> {
    let sitio = sitio(url)?;
    Some(sitio.strip_prefix("www.").unwrap_or(&sitio).to_owned())
}
