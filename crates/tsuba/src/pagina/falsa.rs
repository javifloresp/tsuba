//! La página en las pruebas de la app: sin WebKit ni ventana, pero con su foco. Uno solo lo tiene, como en AppKit: una
//! página o, si ninguna, lo de Iced. La de verdad la prueba `tests/webkit.rs`.

use std::cell::{Cell, RefCell, RefMut};
use std::path::{Path, PathBuf};

use iced::futures::channel::mpsc::UnboundedSender;

use super::destino::{Destino, Edicion, Enseña, Estado, Mira, Permiso, Suceso, Visto};
use crate::layout::Rect;

thread_local! {
    /// La pestaña cuya página tiene el foco de la ventana.
    pub static FOCO: Cell<Option<u64>> = const { Cell::new(None) };
    static NACIDAS: Cell<u32> = const { Cell::new(0) };
}

pub struct Web {
    serie: u64,
    url: RefCell<String>,
    pub oculta: Cell<bool>,
    permiso: RefCell<Permiso>,
    /// Cuál es: una nueva no trae las cookies de otra.
    pub cual: u32,
    pub rect: Rect,
}

#[derive(Default)]
pub struct Tapa {
    pub todo: bool,
    // Los lee WebKit.
    #[allow(dead_code)]
    pub rects: Vec<Rect>,
}

/// La de WebKit compara los acentos (`nativa.rs`).
pub fn una_forma(ruta: &Path) -> PathBuf {
    ruta.to_owned()
}

pub fn escucha(_: UnboundedSender<(u64, Suceso)>) {}

pub fn tapa(_: Tapa) {}

pub fn activa(_: Option<&Web>) {}

impl Web {
    pub fn nueva(serie: u64, rect: Rect) -> Option<Web> {
        NACIDAS.set(NACIDAS.get() + 1);
        Some(Web {
            permiso: RefCell::default(),
            cual: NACIDAS.get(),
            rect,
            serie,
            url: RefCell::default(),
            oculta: Cell::new(false),
        })
    }

    pub fn abre(&self, destino: &Destino) {
        *self.url.borrow_mut() = match destino {
            Destino::Web(url) => url.clone(),
            Destino::Archivo { archivo, .. } => format!("file://{}", archivo.display()),
            Destino::Suelto { .. } => "about:blank".to_owned(),
        };
    }

    pub fn estado(&self) -> Estado {
        let url = self.url.borrow().clone();
        Estado {
            archivo: url.strip_prefix("file://").map(Into::into),
            url,
            ..Estado::default()
        }
    }

    /// Como si la página fuera sola a `url`, por un enlace.
    pub fn va_a(&self, url: &str) {
        url.clone_into(&mut self.url.borrow_mut());
    }

    pub fn permiso(&self) -> RefMut<'_, Permiso> {
        self.permiso.borrow_mut()
    }

    /// Lo que enseña dice de qué página es.
    pub fn mira(&self, que: Mira) -> Enseña {
        let url = self.url.borrow().clone();
        let visto = match que {
            Mira::Captura => Visto::Captura(url.as_bytes().into()),
            Mira::Texto => Visto::Texto(format!("texto de {url}"), false),
            Mira::Consola => Visto::Texto(format!("consola de {url}"), true),
        };
        Box::pin(std::future::ready(Some((url, visto))))
    }

    pub fn atras(&self) {
        self.va_a("https://x.dev/la-de-antes");
    }

    pub fn adelante(&self) {}

    pub fn recarga(&self) {}

    pub fn marco(&self, _: Rect) {}

    pub fn oculta(&self, si: bool) {
        self.oculta.set(si);
    }

    pub fn enfocada(&self) -> bool {
        FOCO.get() == Some(self.serie)
    }

    pub fn enfoca(&self, pagina: bool) {
        FOCO.set(pagina.then_some(self.serie));
    }

    pub fn edita(&self, _: Edicion) {}
}

impl Drop for Web {
    fn drop(&mut self) {
        if self.enfocada() {
            self.enfoca(false);
        }
    }
}
