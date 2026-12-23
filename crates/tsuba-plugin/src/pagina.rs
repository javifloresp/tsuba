//! Lo que hablan `tsuba-agentes pagina` y la app, por un socket suyo y no por el protocolo de plugins: así ningún plugin
//! puede pedir lo que hay en una página. El comando manda un `Pedido` en una línea JSON, y la app contesta una `Respuesta`
//! en otra y cierra.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::PaneRef;

/// El socket, en la carpeta de estado de Tsuba.
pub const SOCK: &str = "pagina.sock";

/// Lo más que mide un pedido.
pub const MAX_PEDIDO: usize = 64 * 1024;

/// Lo más que tarda la app en contestar, pase lo que pase con la página. El comando espera un poco más.
pub const CONTESTA: Duration = Duration::from_secs(9);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pedido {
    /// El `TSUBA_PANE` del panel que pide: la página es la de su pestaña.
    pub pane: PaneRef,
    pub que: Que,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Que {
    /// Abre `que`, un archivo o una dirección. Una ruta relativa es de la carpeta `desde`.
    Abrir {
        que: String,
        desde: PathBuf,
    },
    Captura,
    Texto,
    Consola,
    /// Trae la app al frente en el panel `pane`. No es de una página: es el clic de la persona en la barra del escritorio.
    Ir,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Respuesta {
    /// Se hizo, y esto es lo que hay que decir.
    Listo { dice: String },
    /// La imagen que dejó la app en su carpeta.
    Captura { ruta: PathBuf },
    /// El texto o la consola de la página. `cortado`, si había más.
    Texto { texto: String, cortado: bool },
    /// No se pudo: por qué, y qué hacer.
    No { por: String },
}
