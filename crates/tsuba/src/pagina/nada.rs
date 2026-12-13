//! Fuera de la Mac no hay página: ahí ⌘+clic abre el navegador, y nada crea una `Web`.

use std::cell::RefMut;
use std::path::{Path, PathBuf};

use iced::futures::channel::mpsc::UnboundedSender;

use super::destino::{Destino, Edicion, Enseña, Estado, Mira, Permiso, Suceso};
use crate::layout::Rect;

pub enum Web {}

// Sin página, nadie la lee.
#[allow(dead_code)]
#[derive(Default)]
pub struct Tapa {
    pub todo: bool,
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
    pub fn nueva(_: u64, _: Rect) -> Option<Web> {
        None
    }

    pub fn abre(&self, _: &Destino) {
        match *self {}
    }

    pub fn estado(&self) -> Estado {
        match *self {}
    }

    pub fn permiso(&self) -> RefMut<'_, Permiso> {
        match *self {}
    }

    pub fn mira(&self, _: Mira) -> Enseña {
        match *self {}
    }

    pub fn atras(&self) {
        match *self {}
    }

    pub fn adelante(&self) {
        match *self {}
    }

    pub fn recarga(&self) {
        match *self {}
    }

    pub fn marco(&self, _: Rect) {
        match *self {}
    }

    pub fn oculta(&self, _: bool) {
        match *self {}
    }

    pub fn enfocada(&self) -> bool {
        match *self {}
    }

    pub fn enfoca(&self, _: bool) {
        match *self {}
    }

    pub fn edita(&self, _: Edicion) {
        match *self {}
    }
}
