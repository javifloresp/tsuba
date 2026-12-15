//! La hoja «Nombre y cara» de un proyecto (`rail-y-caras.html`, parte 02, adaptada por el spec 4.4b): a la izquierda
//! la cara grande y los campos «Nombre» y «Lema» (un kanji y una frase, opcional); a la derecha la cara en tres
//! pestañas, «Del repo», «Bushidō» y «Tu imagen», bajo ellas el grabado del panel del proyecto («Automático» o uno de
//! los once, spec principal 6.6), y los botones «Cancelar» y «Guardar». Si hay lados además del de por omisión, bajo el
//! lema va el del proyecto (`lados.html`, «El proyecto elige su lado»). La abren «Nombre y cara del proyecto» en el
//! buscador y ⌘E sobre un renglón del cajón. «Sueltas» no se edita.
//!
//! Lo que lee el disco o trama va en hilos: al abrirla, la imagen del repo (`Message::EdDelRepo`); en «Tu imagen», la
//! que se suelta sobre la ventana o cuya ruta se escribe (`vista`, `Message::EdVista`). Los kanji de «Bushidō» son las
//! caras genéricas que el riel ya tramó al arrancar.

use std::path::{Path, PathBuf};

use iced::ContentFit;
use iced::alignment::Horizontal;
use iced::widget::image::FilterMethod;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{LineHeight, Span, Wrapping};
use iced::widget::{
    column, container, image, operation, pin, rich_text, row, scrollable, space, span, stack, text,
    text_input,
};
use iced::{Border, Center, Color, Element, Fill, Font, Padding, Task};

use crate::app::{App, Message};
use crate::cajon::campo_estilo;
use crate::caras::{
    FACE_PX, Tramada, kanji_del_nombre, kanji_generico, tramar_del_repo, tramar_imagen,
};
use crate::dossier::desvanece;
use crate::grabados::{Grabado, TODOS};
use crate::idioma::t;
use crate::lados::{self, LadoId, Lados};
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, GHOST_FONT, TEXT_BOLD, TEXT_FONT, UI_FONT, UI_SIZE, fade};
use crate::proyecto::{ProyectoId, nombre_por_omision};
use crate::proyectos::{Cara, Lema};
use crate::rail::{EMPTY, cara_de};
use crate::salir::{BUTTON_H, act};
use crate::tocable::{self, ENCOGE, ENCOGE_RENGLON, Tocable};

/// Los kanji que se eligen en «Bushidō», en su orden. 道 también: solo es la cara genérica de «Sueltas».
pub const BUSHIDO: [char; 8] = ['道', '義', '勇', '仁', '礼', '誠', '忠', '忍'];
/// Cómo se leen, bajo cada uno (boceto `.tile span`).
const ROMAJI: [&str; 8] = ["Dō", "Gi", "Yū", "Jin", "Rei", "Makoto", "Chū", "Nin"];
/// Lo que dice la hoja cuando la ruta de «Tu imagen» no se puede leer.
pub const ILEGIBLE: &str = "No pude leer esa imagen";

/// Los `text_input` de la hoja.
const NOMBRE: &str = "tsuba.nyc.nombre";
const KANJI: &str = "tsuba.nyc.kanji";
const FRASE: &str = "tsuba.nyc.frase";
const RUTA: &str = "tsuba.nyc.ruta";

/// El ancho de la hoja y su alto (boceto `.sheet`): lo que pide la más alta de sus dos columnas, con su borde.
const W: f32 = 980.0;
const H: f32 = if LEFT_H > RIGHT_H { LEFT_H } else { RIGHT_H };
const LEFT_H: f32 = 2.0 + LEFT_TOP + BIG + 2.0 + GAP_L + FIELD + GAP_L + FIELD + LEFT_BOTTOM;
/// La de la derecha: las pestañas, lo más alto de una (los ocho kanji de «Bushidō»), el grabado y los botones.
const RIGHT_H: f32 = 2.0
    + RIGHT_TOP
    + TAB_H
    + GAP_R
    + (2.0 * TILE_H + TILE_GAP)
    + 2.0 * GAP_R
    + GRABADO_H
    + GAP_R
    + BUTTON_H
    + RIGHT_BOTTOM;
/// El pie de la hoja, con los botones: queda fijo abajo aunque lo de arriba haga scroll.
const PIE_H: f32 = GAP_R + BUTTON_H + RIGHT_BOTTOM;
/// Lo de arriba del pie, por dentro del borde: las dos columnas sin los botones. Si la hoja no cabe en el cuerpo de la
/// ventana, esto hace scroll por dentro. Con el lado y su aviso puede pedir más (`arriba_h`).
const ARRIBA_H: f32 = H - 2.0 - PIE_H;
// La columna de la izquierda cabe entera arriba del pie.
const _: () = assert!(LEFT_H + PIE_H <= H);
/// La columna de la izquierda (`.left`): sus márgenes, la cara grande (15 px por px de la cara) y sus dos campos.
const PAD_X: f32 = 28.0;
const LEFT_TOP: f32 = 28.0;
const LEFT_BOTTOM: f32 = 24.0;
const BIG: f32 = 15.0 * FACE_PX as f32;
const LEFT_W: f32 = 2.0 * PAD_X + BIG + 2.0;
const GAP_L: f32 = 18.0;
/// Las marcas en dos esquinas de la cara grande (`.big::before`, `.big::after`): su lado y lo que dejan del borde.
const MARK: f32 = 12.0;
const MARK_IN: f32 = 8.0;
/// Un campo: su rótulo, lo que deja y su marco, con su margen por dentro (`.field .input`).
const LABEL_SIZE: f32 = 11.0;
const LABEL_H: f32 = 14.0;
const FIELD_GAP: f32 = 8.0;
const NAME_H: f32 = 46.0;
const FIELD: f32 = LABEL_H + FIELD_GAP + NAME_H;
const FIELD_PAD: f32 = 13.0;
/// El nombre, y la frase y el kanji del lema.
const NAME_SIZE: f32 = 18.0;
const FRASE_SIZE: f32 = 13.0;
const KANJI_SIZE: f32 = 18.0;
const KANJI_W: f32 = 24.0;
const LEMA_GAP: f32 = 10.0;
/// La columna de la derecha (`.right`): sus márgenes y lo que deja entre las pestañas, lo de cada una y los botones.
const RIGHT_TOP: f32 = 24.0;
const RIGHT_BOTTOM: f32 = 22.0;
const GAP_R: f32 = 16.0;
/// Las pestañas (`.tabs`): su alto, con su raya, y lo que dejan entre ellas.
const TAB_H: f32 = 38.0;
const TAB_GAP: f32 = 22.0;
/// Los kanji de «Bushidō» (`.tiles`): cada cara a 7 px por px, su rótulo, cuántos por fila y lo que dejan entre ellos.
const TILE: f32 = 7.0 * FACE_PX as f32;
const TILE_LABEL_H: f32 = 24.0;
const TILE_H: f32 = TILE + 2.0 + 1.0 + TILE_LABEL_H;
const COLS: usize = 4;
const TILE_GAP: f32 = 10.0;
/// Las filas del grabado: su rótulo, y «Automático» y las quince miniaturas, cada una de `THUMB` con su borde de 1 px.
/// Eran 56 px con doce; con quince, para que quepan en dos filas, son 48.
/// En una sola fila no caben: «Automático» y las `PRIMERA` primeras van arriba y las demás debajo, de a `POR_FILA`, a
/// `THUMB_GAP`.
/// «Automático» lleva su rótulo con `AUTO_PAD` a cada lado.
const THUMB: f32 = 48.0;
const THUMB_GAP: f32 = 8.0;
const AUTO_PAD: f32 = 12.0;
const PRIMERA: usize = 7;
const POR_FILA: usize = 9;
const FILAS: usize = 1 + (TODOS.len() - PRIMERA).div_ceil(POR_FILA);
/// Lo que mide en el boceto, con dos filas de miniaturas de 56, y lo que sobra con las de ahora, que va arriba: así la
/// hoja mide lo mismo y las miniaturas siguen al fondo.
const GRABADO_H: f32 = LABEL_H + FIELD_GAP + 2.0 * (56.0 + 2.0) + THUMB_GAP;
const SOBRA: f32 =
    2.0 * (56.0 + 2.0) + THUMB_GAP - FILAS as f32 * (THUMB + 2.0) - (FILAS - 1) as f32 * THUMB_GAP;
const _: () = assert!(SOBRA >= 0.0);
/// El lado, bajo el lema (`lados.html`): cada botón (`.seg span`) y la letra de su nombre, la pista de debajo (`.hint`)
/// y el aviso (`.aviso`), con su margen por dentro y lo que su borde y su fondo llevan del óxido. Todo a lo ancho de la
/// cara grande, con su marco (`LEFT_IN`).
const LADO_H: f32 = 36.0;
const LADO_SIZE: f32 = 12.0;
const PISTA_SIZE: f32 = 12.0;
const PISTA_RENGLON: f32 = 18.0;
const AVISO_SIZE: f32 = 13.0;
const AVISO_RENGLON: f32 = 19.5;
const AVISO_PAD_Y: f32 = 10.0;
const AVISO_PAD_X: f32 = 14.0;
const AVISO_BORDE: f32 = 0.55;
const AVISO_FONDO: f32 = 0.07;
const LEFT_IN: f32 = BIG + 2.0;
/// El lugar donde se suelta una imagen.
const DROP_H: f32 = 180.0;
const BUTTON_GAP: f32 = 10.0;

const NOMBRE_LABEL: &str = "NOMBRE";
const LEMA_LABEL: &str = "LEMA · OPCIONAL";
const RUTA_LABEL: &str = "RUTA";
const KANJI_PLACEHOLDER: &str = "字";
const FRASE_PLACEHOLDER: &str = "una frase corta";
const RUTA_PLACEHOLDER: &str = "/ruta/de/la/imagen.png y Enter";
const SUELTA: &str = "Suelta aquí una imagen";
const SIN_IMAGEN: &str = "Este repo no trae imagen";
const LEYENDO: &str = "…";
const GRABADO_LABEL: &str = "GRABADO";
const AUTOMATICO: &str = "AUTOMÁTICO";
const CANCELAR: &str = "CANCELAR";
const GUARDAR: &str = "GUARDAR";
/// Las pestañas, en su orden.
const PESTANAS: [(PestanaCara, &str); 3] = [
    (PestanaCara::DelRepo, "DEL REPO"),
    (PestanaCara::Bushido, "BUSHIDŌ"),
    (PestanaCara::TuImagen, "TU IMAGEN"),
];

/// Las tres fuentes de la cara, una por pestaña.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PestanaCara {
    DelRepo,
    Bushido,
    TuImagen,
}

/// Los campos de texto de la hoja.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Campo {
    Nombre,
    Frase,
    Ruta,
}

/// Lo que se edita en la hoja, y las caras que muestra: sin teñir, para que sigan al tema con la hoja abierta.
#[derive(Clone, Debug)]
pub struct Edicion {
    pub id: ProyectoId,
    pub nombre: String,
    /// El kanji del lema.
    pub kanji: Option<char>,
    /// La frase del lema.
    pub frase: String,
    /// La cara elegida; `None`, la de siempre (`caras::tramar`).
    pub cara: Option<Cara>,
    /// El grabado elegido; `None`, «Automático» (`grabados::por_nombre`).
    pub grabado: Option<Grabado>,
    pub pestana: PestanaCara,
    /// Lo escrito en el campo de la ruta de «Tu imagen».
    pub ruta: String,
    /// La última imagen de «Tu imagen» que se pudo leer, tramada.
    pub vista: Option<Tramada>,
    /// El nombre de siempre (`nombre_por_omision`): el que queda con el campo vacío, y lo que el campo dice vacío.
    pub por_omision: String,
    /// El número del último pedido de «Tu imagen»: lo que vuelva de uno anterior se descarta.
    pub pedido: u64,
    /// La última ruta pedida no se pudo leer: la hoja dice `ILEGIBLE`.
    pub ilegible: bool,
    /// La imagen del repo: `None` mientras se lee; luego, si trae, su ruta en el repo y su cara.
    pub del_repo: Option<Option<(String, Tramada)>>,
    /// La cara que tenía el proyecto al abrir la hoja, la del riel.
    pub actual: Tramada,
    /// Los kanji de `BUSHIDO`, en su orden: las caras genéricas.
    pub mosaico: Vec<Tramada>,
    /// El lado elegido; `None`, el de por omisión.
    pub lado: Option<LadoId>,
    /// El lado del proyecto al abrir la hoja (`App::lado_de`): el que el aviso dice que dejan.
    pub antes: Option<LadoId>,
    /// Los paneles de las pestañas del proyecto que no están en el lado elegido (`App::ed_lado`): siguen con las
    /// cuentas con que abrieron.
    pub siguen: usize,
}

impl Edicion {
    fn campo(&self, campo: Campo) -> &String {
        match campo {
            Campo::Nombre => &self.nombre,
            Campo::Frase => &self.frase,
            Campo::Ruta => &self.ruta,
        }
    }

    fn campo_mut(&mut self, campo: Campo) -> &mut String {
        match campo {
            Campo::Nombre => &mut self.nombre,
            Campo::Frase => &mut self.frase,
            Campo::Ruta => &mut self.ruta,
        }
    }

    /// La cara que se ve en grande: la elegida si ya se tiene tramada; si no, la de ahora.
    fn grande(&self) -> &Tramada {
        let elegida = match &self.cara {
            Some(Cara::Kanji(k)) => BUSHIDO
                .iter()
                .position(|b| b == k)
                .and_then(|i| self.mosaico.get(i)),
            Some(Cara::Imagen(_)) => self.vista.as_ref(),
            Some(Cara::Repo) => self
                .del_repo
                .as_ref()
                .and_then(|r| r.as_ref())
                .map(|(_, t)| t),
            None => None,
        };
        elegida.unwrap_or(&self.actual)
    }
}

/// Lo que hace el hilo de «Tu imagen»: trama la imagen en `ruta` (`tramar_imagen`). Lee el disco: nunca en el hilo de
/// la interfaz.
pub(crate) fn vista(pedido: u64, ruta: PathBuf) -> Message {
    let cara = tramar_imagen(&ruta);
    Message::EdVista(pedido, ruta, cara)
}

impl App {
    /// Abre la hoja de `id` con lo que tiene en la lista, en la pestaña de su cara y con el foco en «Nombre», y manda a
    /// leer la imagen de su repo en un hilo. «Sueltas» no se edita.
    pub(crate) fn editar_proyecto(&mut self, id: ProyectoId) -> Task<Message> {
        let ProyectoId::Repo(root) = &id else {
            return Task::none();
        };
        let root = root.clone();
        let guardado = self.proyectos.todos.iter().find(|p| p.id == id);
        let por_omision = nombre_por_omision(&id, guardado.and_then(|p| p.origin.as_deref()));
        let lema = guardado.and_then(|p| p.lema.clone());
        let cara = guardado.and_then(|p| p.cara.clone());
        let grabado = guardado.and_then(|p| p.grabado);
        let pestana = match &cara {
            Some(Cara::Kanji(_)) => PestanaCara::Bushido,
            Some(Cara::Imagen(_)) => PestanaCara::TuImagen,
            Some(Cara::Repo) | None => PestanaCara::DelRepo,
        };
        let ruta = match &cara {
            Some(Cara::Imagen(path)) => path.display().to_string(),
            _ => String::new(),
        };
        // Cada hoja sigue la cuenta de la anterior: lo que vuelva de un pedido de aquella no cae en esta.
        let pedido = self.edicion.as_ref().map_or(0, |e| e.pedido) + 1;
        let mosaico = BUSHIDO
            .iter()
            .map(|k| self.genericas.get(k).unwrap_or(&EMPTY).clone())
            .collect();
        let lado = self.lado_de(&id);
        self.edicion = Some(Edicion {
            nombre: self.proyectos.nombre(&id),
            kanji: lema.as_ref().and_then(|l| l.kanji),
            frase: lema.map(|l| l.frase).unwrap_or_default(),
            cara,
            grabado,
            pestana,
            ruta,
            vista: None,
            por_omision,
            pedido,
            ilegible: false,
            del_repo: None,
            actual: cara_de(self, &id).clone(),
            mosaico,
            lado: lado.clone(),
            antes: lado,
            siguen: 0,
            id: id.clone(),
        });
        self.layers.open(Layer::NombreYCara, self.now);
        // Si el hilo se cae, el repo queda sin imagen.
        let leer = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || tramar_del_repo(&root))
                    .await
                    .ok()
                    .flatten()
            },
            move |imagen| Message::EdDelRepo(id.clone(), imagen),
        );
        Task::batch([operation::focus(NOMBRE), leer])
    }

    fn nyc_open(&self) -> bool {
        self.layers.top() == Some(&Layer::NombreYCara)
    }

    /// La hoja abierta, para cambiarla; `None` si se cerró o se está yendo.
    fn abierta(&mut self) -> Option<&mut Edicion> {
        if self.nyc_open() {
            self.edicion.as_mut()
        } else {
            None
        }
    }

    /// Lo escrito (o, con `pegado`, lo pegado) en un campo de la hoja. Escribir otra ruta quita el aviso de la anterior.
    pub(crate) fn ed_texto(&mut self, campo: Campo, texto: String, pegado: bool) {
        let escrito = match &self.edicion {
            Some(e) => pegado || self.typed(e.campo(campo), &texto),
            None => false,
        };
        if let (true, Some(e)) = (escrito, self.abierta()) {
            *e.campo_mut(campo) = texto;
            if campo == Campo::Ruta {
                e.ilegible = false;
            }
        }
    }

    /// El kanji del lema (o, con `pegado`, el pegado). Con ⌘ apretado el campo escribe la letra del acorde: de lo
    /// escrito solo cuenta borrar; lo pegado (⌘V) sí cuenta.
    pub(crate) fn ed_kanji(&mut self, kanji: Option<char>, pegado: bool) {
        if !pegado && self.modifiers.logo() && kanji.is_some() {
            return;
        }
        if let Some(e) = self.abierta() {
            e.kanji = kanji.filter(|c| !c.is_whitespace());
        }
    }

    pub(crate) fn ed_pestana(&mut self, pestana: PestanaCara) {
        if let Some(e) = self.abierta() {
            e.pestana = pestana;
        }
    }

    pub(crate) fn ed_cara(&mut self, cara: Cara) {
        if let Some(e) = self.abierta() {
            e.cara = Some(cara);
        }
    }

    /// Un clic en «Automático» (`None`) o en un grabado.
    pub(crate) fn ed_grabado(&mut self, grabado: Option<Grabado>) {
        if let Some(e) = self.abierta() {
            e.grabado = grabado;
        }
    }

    /// Un clic en un lado (`None`, el de por omisión). Cuenta los paneles de las pestañas del proyecto cuyo lado
    /// (`Slot::lado`) no es el elegido, también los de un lado que ya no está en la lista. Volver al lado de antes no
    /// cuenta ninguno: no cambia nada, y el aviso diría que siguen en el mismo al que vuelven.
    pub(crate) fn ed_lado(&mut self, lado: Option<LadoId>) {
        let Some(e) = self.edicion.as_ref().filter(|_| self.nyc_open()) else {
            return;
        };
        let siguen = if lado == e.antes {
            0
        } else {
            self.tabs
                .iter()
                .filter(|tab| tab.proyecto == e.id)
                .flat_map(|tab| tab.root.leaves())
                .filter(|p| self.panes.get(p).is_some_and(|slot| slot.lado != lado))
                .count()
        };
        if let Some(e) = self.abierta() {
            e.lado = lado;
            e.siguen = siguen;
        }
    }

    /// Enter en el campo de la ruta: esa imagen se trama en un hilo. «~/» es la casa. Con ⌘, Alt o Ctrl apretados no:
    /// el campo dispara su `on_submit` con cualquier Enter, como en la paleta.
    pub(crate) fn ed_abrir_ruta(&mut self) -> Task<Message> {
        let m = self.modifiers;
        if m.logo() || m.alt() || m.control() {
            return Task::none();
        }
        let home = self.home.clone();
        let Some(e) = self.abierta() else {
            return Task::none();
        };
        let escrita = e.ruta.trim();
        if escrita.is_empty() {
            return Task::none();
        }
        let ruta = match (escrita.strip_prefix("~/"), home) {
            (Some(resto), Some(home)) => home.join(resto),
            _ => PathBuf::from(escrita),
        };
        self.ed_imagen(ruta)
    }

    /// Un archivo que se soltó sobre la ventana: con la hoja abierta en «Tu imagen», su ruta va al campo y se trama.
    pub(crate) fn archivo_soltado(&mut self, ruta: PathBuf) -> Task<Message> {
        match self.abierta() {
            Some(e) if e.pestana == PestanaCara::TuImagen => {
                e.ruta = ruta.display().to_string();
                self.ed_imagen(ruta)
            }
            _ => Task::none(),
        }
    }

    /// Manda a tramar la imagen en `ruta` en un hilo (`vista`), como un pedido nuevo.
    fn ed_imagen(&mut self, ruta: PathBuf) -> Task<Message> {
        let Some(e) = self.abierta() else {
            return Task::none();
        };
        e.pedido += 1;
        e.ilegible = false;
        let pedido = e.pedido;
        // Si el hilo se cae, como si no se pudiera leer.
        let otra = ruta.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || vista(pedido, ruta))
                    .await
                    .unwrap_or(Message::EdVista(pedido, otra, None))
            },
            |m| m,
        )
    }

    /// Volvió la imagen de «Tu imagen»: si es del último pedido, se vuelve la cara elegida; si no se pudo leer, la hoja
    /// lo dice y la cara no cambia.
    pub(crate) fn ed_vista(&mut self, pedido: u64, ruta: PathBuf, vista: Option<Tramada>) {
        let Some(e) = self.abierta().filter(|e| e.pedido == pedido) else {
            return;
        };
        match vista {
            Some(t) => {
                e.vista = Some(t);
                e.cara = Some(Cara::Imagen(ruta));
            }
            None => e.ilegible = true,
        }
    }

    /// Volvió la imagen del repo de `id`: si la hoja es la suya, «Del repo» la muestra.
    pub(crate) fn ed_del_repo(&mut self, id: &ProyectoId, imagen: Option<(PathBuf, Tramada)>) {
        let Some(e) = self.edicion.as_mut().filter(|e| &e.id == id) else {
            return;
        };
        let ProyectoId::Repo(root) = id else {
            return;
        };
        e.del_repo = Some(imagen.map(|(path, t)| (en_repo(root, &path), t)));
    }

    /// «Guardar»: lo de la hoja va a la lista (`Proyectos::cambiar`), con el lado elegido, la cara del riel se vuelve a
    /// pedir y la hoja se cierra. Un nombre vacío, o el de siempre, queda como el de siempre. Si la cara es un kanji y
    /// el lema también, el del lema es el de la cara (spec 4.2, `kanji_de_la_cara`). Un lema sin kanji ni frase no se
    /// guarda. Con ⌘, Alt o Ctrl apretados no: los campos disparan su `on_submit` con cualquier Enter.
    pub(crate) fn ed_guardar(&mut self) {
        let m = self.modifiers;
        if m.logo() || m.alt() || m.control() || !self.nyc_open() {
            return;
        }
        let Some(e) = &self.edicion else {
            return;
        };
        let nombre = e.nombre.trim();
        let nombre = (nombre != e.por_omision).then(|| nombre.to_owned());
        // La cara se trama con el nombre que queda: el escrito o, vacío, el de siempre.
        let queda = nombre
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| e.por_omision.clone());
        let de_la_cara = kanji_de_la_cara(e.cara.as_ref(), e.del_repo.as_ref(), &queda);
        let kanji = e.kanji.map(|k| de_la_cara.unwrap_or(k));
        let frase = e.frase.trim().to_owned();
        let lema = (kanji.is_some() || !frase.is_empty()).then_some(Lema { kanji, frase });
        let (id, cara, lado) = (e.id.clone(), e.cara.clone(), e.lado.clone());
        self.proyectos
            .cambiar(&id, nombre, lema, cara, e.grabado, lado);
        self.proyectos_changed = true;
        // `pedir_caras` la vuelve a pedir al terminar este mensaje.
        self.caras.remove(&id);
        self.layers.close(self.now);
    }

    /// La hoja en px lógicos de la ventana: centrada en el cuerpo, `W` × `H` (o lo que pidan el lado y su aviso, si es
    /// más) sin pasar de él.
    pub(crate) fn nyc_rect(&self) -> Rect {
        let body = self.body();
        let alto = self
            .edicion
            .as_ref()
            .map_or(H, |e| arriba_h(e, &self.lados, self.lang) + 2.0 + PIE_H);
        let (w, h) = (W.min(body.w), alto.min(body.h));
        Rect {
            x: (body.x + (body.w - w) / 2.0).round(),
            y: (body.y + (body.h - h) / 2.0).round(),
            w,
            h,
        }
    }
}

/// El kanji que muestra la cara, si es un kanji (Ruling R21): el elegido o, con la cara de siempre (`None` o
/// `Cara::Repo`) en un repo que ya se sabe sin imagen, el de `nombre` (`kanji_del_nombre`) o uno genérico. Mientras no
/// se sabe si el repo trae imagen (`del_repo` en `None`), ninguno. Puro: no lee el disco.
fn kanji_de_la_cara(
    cara: Option<&Cara>,
    del_repo: Option<&Option<(String, Tramada)>>,
    nombre: &str,
) -> Option<char> {
    match (cara, del_repo) {
        (Some(Cara::Kanji(k)), _) => Some(*k),
        (Some(Cara::Repo) | None, Some(None)) => {
            Some(kanji_del_nombre(nombre).unwrap_or_else(|| kanji_generico(nombre)))
        }
        _ => None,
    }
}

/// Lo de arriba del pie (`ARRIBA_H`), o lo que pida la columna de la izquierda con el lado y su aviso, si es más.
fn arriba_h(e: &Edicion, lados: &Lados, lang: &str) -> f32 {
    ARRIBA_H.max(LEFT_H - 2.0 + lado_h(e, lados, lang))
}

/// Lo que el lado suma a la columna de la izquierda: nada sin lados creados; si no, su campo (`.field`: rótulo,
/// botones y pista) y, si hay, el aviso.
fn lado_h(e: &Edicion, lados: &Lados, lang: &str) -> f32 {
    if lados.otros.is_empty() {
        return 0.0;
    }
    let n = 1 + lados.otros.len();
    let botones = if n == 2 {
        LADO_H
    } else {
        n as f32 * LADO_H + (n - 1) as f32
    };
    let pista = crate::font::alto(pista(lang), TEXT_FONT, PISTA_SIZE, PISTA_RENGLON, LEFT_IN);
    let campo = GAP_L + LABEL_H + FIELD_GAP + botones + 2.0 + FIELD_GAP + pista;
    campo + aviso(e, lados, lang).map_or(0.0, |(fuerte, resto)| GAP_L + aviso_h(fuerte, resto))
}

/// Lo que dice debajo de los botones: sin Codex mientras no se muestre (`lados::MOSTRAR_CODEX`).
fn pista(lang: &str) -> &'static str {
    if lados::MOSTRAR_CODEX {
        t(lang, "lado-pista-codex")
    } else {
        t(lang, "lado-pista")
    }
}

/// El nombre del lado `id` en la hoja: el suyo o, con `None` o uno que ya no está, el del de por omisión, que vacío es
/// el del catálogo.
fn nombre_lado(id: Option<&LadoId>, lados: &Lados, lang: &str) -> String {
    match id.and_then(|id| lados.buscar(id)) {
        Some(lado) => lado.nombre.clone(),
        None if lados.omision.nombre.is_empty() => t(lang, "lado-omision").to_owned(),
        None => lados.omision.nombre.clone(),
    }
}

/// El aviso de las terminales que siguen en el lado de antes, si hay (`Edicion::siguen`): lo que va en negritas y lo
/// demás.
pub(crate) fn aviso(e: &Edicion, lados: &Lados, lang: &str) -> Option<(String, String)> {
    let (fuerte, resto) = match e.siguen {
        0 => return None,
        1 => ("lado-sigue", "lado-se-queda"),
        _ => ("lado-siguen", "lado-se-quedan"),
    };
    let fuerte = t(lang, fuerte)
        .replace("{n}", &e.siguen.to_string())
        .replace("{viejo}", &nombre_lado(e.antes.as_ref(), lados, lang));
    let resto = t(lang, resto).replace("{nuevo}", &nombre_lado(e.lado.as_ref(), lados, lang));
    Some((fuerte, resto))
}

/// Los dos tramos del aviso: el de negritas en tinta y lo demás en `suave`, como el boceto (`.aviso b`).
fn tramos_aviso(fuerte: String, resto: String, alpha: f32) -> [Span<'static, (), Font>; 2] {
    [
        span(fuerte)
            .font(TEXT_BOLD)
            .color(fade(look::tinta(), alpha)),
        span(format!(" {resto}")).color(fade(look::suave(), alpha)),
    ]
}

/// Lo que mide el aviso a lo alto, con su margen y su borde.
fn aviso_h(fuerte: String, resto: String) -> f32 {
    let room = LEFT_IN - 2.0 - 2.0 * AVISO_PAD_X;
    let texto = crate::font::alto_tramos(
        &tramos_aviso(fuerte, resto, 1.0),
        TEXT_FONT,
        AVISO_SIZE,
        AVISO_RENGLON,
        room,
    );
    texto + 2.0 * AVISO_PAD_Y + 2.0
}

/// `path` dentro de `root`, como se lee en el repo: «.github/icon.svg».
fn en_repo(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Lo de adentro de la hoja en `at` (sin su placa ni su borde, que pone `layers::sheet`), fundido con `alpha`. Abierta
/// (`open`), sus campos se escriben; la que se va los deja como texto, sin quedarse con el foco mientras se funde. Con
/// `reducir`, sus botones cambian de estado sin tiempo.
pub fn hoja<'a>(
    e: &'a Edicion,
    lados: &Lados,
    lang: &str,
    at: Rect,
    alpha: f32,
    open: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let (w, h) = ((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0));
    let arriba_h = arriba_h(e, lados, lang);
    let left = column![
        grande(e, alpha),
        campo(NOMBRE_LABEL, nombre(e, alpha, open), alpha),
        campo(LEMA_LABEL, lema(e, alpha, open), alpha),
    ]
    .extend(lado(e, lados, lang, alpha, open, reducir))
    .spacing(GAP_L)
    .padding(Padding {
        top: LEFT_TOP,
        right: PAD_X,
        bottom: LEFT_BOTTOM,
        left: PAD_X,
    })
    .width(LEFT_W)
    .height(arriba_h);
    let edge = fade(look::linea_suave(), alpha);
    let raya = || {
        container(space())
            .width(1.0)
            .height(Fill)
            .style(move |_| container::Style::default().background(edge))
    };
    let right = column![
        pestanas(e, alpha, open, reducir),
        contenido(e, alpha, open, reducir),
        space().height(Fill),
        grabados(e, alpha, open, reducir),
    ]
    .spacing(GAP_R)
    .padding(Padding {
        top: RIGHT_TOP,
        right: PAD_X,
        bottom: 0.0,
        left: PAD_X,
    })
    .width(Fill)
    .height(arriba_h);
    let arriba = desvanece(
        scrollable(row![left, raya(), right].width(w).height(arriba_h))
            .direction(Direction::Vertical(Scrollbar::hidden()))
            .width(w)
            .height(Fill),
        fade(look::alzado(), alpha),
    );
    let botones = row![
        space().width(Fill),
        act(
            None,
            CANCELAR,
            false,
            Message::CloseLayer,
            alpha,
            !open,
            reducir
        ),
        act(
            None,
            GUARDAR,
            true,
            Message::EdGuardar,
            alpha,
            !open,
            reducir
        ),
    ]
    .spacing(BUTTON_GAP)
    .padding(Padding {
        top: GAP_R,
        right: PAD_X,
        bottom: RIGHT_BOTTOM,
        left: PAD_X,
    })
    .width(Fill);
    let pie = row![space().width(LEFT_W), raya(), botones]
        .width(w)
        .height(PIE_H);
    // Dentro de su línea de 1 px.
    container(column![arriba, pie].width(w).height(h))
        .padding(1.0)
        .into()
}

/// La cara grande con su marco y sus dos marcas de esquina, abajo a la izquierda y arriba a la derecha.
fn grande<'a>(e: &'a Edicion, alpha: f32) -> Element<'a, Message> {
    let side = BIG + 2.0;
    let frame = fade(look::linea(), alpha);
    let marco = container(
        image(e.grande().en_tinta())
            .width(BIG)
            .height(BIG)
            .filter_method(FilterMethod::Nearest)
            .opacity(alpha),
    )
    .padding(1.0)
    .style(move |_| container::Style::default().border(borde(frame)));
    let mark = fade(look::linea_fuerte(), alpha);
    let linea = move |w: f32, h: f32, x: f32, y: f32| {
        pin(container(space())
            .width(w)
            .height(h)
            .style(move |_| container::Style::default().background(mark)))
        .position(iced::Point::new(x, y))
    };
    let (cerca, lejos) = (MARK_IN, side - MARK_IN);
    stack![
        marco,
        linea(1.0, MARK, cerca, lejos - MARK),
        linea(MARK, 1.0, cerca, lejos - 1.0),
        linea(1.0, MARK, lejos - 1.0, cerca),
        linea(MARK, 1.0, lejos - MARK, cerca),
    ]
    .into()
}

/// Un campo: su rótulo y, debajo, `input` en su marco (`.field`).
fn campo<'a>(label: &'static str, input: Element<'a, Message>, alpha: f32) -> Element<'a, Message> {
    let frame = fade(look::linea(), alpha);
    column![
        rotulo(label, alpha),
        container(input)
            .width(Fill)
            .height(NAME_H)
            .padding([0.0, FIELD_PAD])
            .align_y(Center)
            .clip(true)
            .style(move |_| container::Style::default().border(borde(frame))),
    ]
    .spacing(FIELD_GAP)
    .into()
}

/// El lado del proyecto, si hay lados creados: su campo (`.field`), con un botón por lado (`.seg`), dos lado a lado y
/// más en lista, y la pista debajo; luego, si hay, el aviso en su marco de óxido (`.aviso`). Cada lado se enciende como
/// una `opcion` (letra `suave`, tinta encima), y el elegido es la pastilla (`tocable::pastilla`), a la que se cruza en
/// `MEDIO`; su nombre va sin color y toma la letra del estado. En lista encogen como renglones. Mientras la hoja se va,
/// no responden.
fn lado<'a>(
    e: &Edicion,
    lados: &Lados,
    lang: &str,
    alpha: f32,
    open: bool,
    reducir: bool,
) -> Vec<Element<'a, Message>> {
    if lados.otros.is_empty() {
        return Vec::new();
    }
    let opciones = std::iter::once((None, lados.omision.kanji))
        .chain(lados.otros.iter().map(|l| (Some(l.id.clone()), l.kanji)));
    let dos = lados.otros.len() == 1;
    let edge = fade(look::linea(), alpha);
    let raya = move |w: iced::Length, h: iced::Length| -> Element<'a, Message> {
        container(space())
            .width(w)
            .height(h)
            .style(move |_| container::Style::default().background(edge))
            .into()
    };
    let mut botones = Vec::new();
    for (i, (id, kanji)) in opciones.enumerate() {
        if i > 0 {
            botones.push(if dos {
                raya(1.0.into(), LADO_H.into())
            } else {
                raya(Fill, 1.0.into())
            });
        }
        let on = e.lado == id;
        let nombre = format!("{kanji} {}", nombre_lado(id.as_ref(), lados, lang));
        let body = container(
            text(nombre)
                .font(UI_FONT)
                .size(LADO_SIZE)
                .wrapping(Wrapping::None),
        )
        .width(Fill)
        .height(LADO_H)
        .padding([0.0, FIELD_PAD])
        .align_x(if dos {
            Horizontal::Center
        } else {
            Horizontal::Left
        })
        .align_y(Center)
        .clip(true);
        let encoge = if dos { ENCOGE } else { ENCOGE_RENGLON };
        botones.push(Element::new(
            Tocable::new(
                body,
                tocable::opcion(nada(), look::suave(), look::tinta()).encoge(encoge),
            )
            .elegida(tocable::pastilla().encoge(encoge), on)
            .width(Fill)
            .height(LADO_H)
            .alfa(alpha)
            .on_press(Some(Message::EdLado(id)))
            .inerte(!open)
            .reducir(reducir),
        ));
    }
    let control: Element<'a, Message> = if dos {
        row(botones).into()
    } else {
        column(botones).into()
    };
    let pista = text(pista(lang))
        .font(TEXT_FONT)
        .size(PISTA_SIZE)
        .line_height(LineHeight::Absolute(PISTA_RENGLON.into()))
        .wrapping(Wrapping::WordOrGlyph)
        .color(fade(look::tenue(), alpha));
    let mut piezas = vec![
        column![
            rotulo(t(lang, "lado-rotulo"), alpha),
            container(control)
                .padding(1.0)
                .width(Fill)
                .style(move |_| container::Style::default().border(borde(edge))),
            pista,
        ]
        .spacing(FIELD_GAP)
        .into(),
    ];
    if let Some((fuerte, resto)) = aviso(e, lados, lang) {
        let oxido = look::oxido();
        let marco = fade(
            Color {
                a: oxido.a * AVISO_BORDE,
                ..oxido
            },
            alpha,
        );
        let tinte = fade(
            Color {
                a: oxido.a * AVISO_FONDO,
                ..oxido
            },
            alpha,
        );
        piezas.push(
            container(
                rich_text(tramos_aviso(fuerte, resto, alpha))
                    .font(TEXT_FONT)
                    .size(AVISO_SIZE)
                    .line_height(LineHeight::Absolute(AVISO_RENGLON.into()))
                    .wrapping(Wrapping::WordOrGlyph),
            )
            .padding([AVISO_PAD_Y, AVISO_PAD_X])
            .width(Fill)
            .style(move |_| {
                container::Style::default()
                    .background(tinte)
                    .border(borde(marco))
            })
            .into(),
        );
    }
    piezas
}

/// Un rótulo en mayúsculas (`.label`).
fn rotulo<'a>(label: &'static str, alpha: f32) -> Element<'a, Message> {
    text(label)
        .font(UI_FONT)
        .size(LABEL_SIZE)
        .line_height(iced::widget::text::LineHeight::Absolute(LABEL_H.into()))
        .wrapping(Wrapping::None)
        .color(fade(look::apagado(), alpha))
        .into()
}

/// Lo que hace un campo de la hoja: qué manda lo escrito, de qué campo es (para lo pegado) y qué hace Enter.
type Escribe = (fn(String) -> Message, Campo, Message);

/// Un `text_input` de la hoja sin marco propio, en `letra` (fuente y tamaño), o su texto si la hoja se va o el campo
/// no se escribe (`on`). Vacío dice `placeholder`.
fn entrada<'a>(
    id: &'static str,
    placeholder: &str,
    value: &str,
    (font, size): (iced::Font, f32),
    on: Option<Escribe>,
    alpha: f32,
    open: bool,
) -> Element<'a, Message> {
    match on.filter(|_| open) {
        Some((input, campo, submit)) => text_input(placeholder, value)
            .id(id)
            .on_input(input)
            .on_paste(move |s| Message::EdPegado(campo, s))
            .on_submit(submit)
            .font(font)
            .size(size)
            .padding(0)
            .style(move |_, _| campo_estilo(alpha))
            .into(),
        None => {
            let (shown, color) = if value.is_empty() {
                (placeholder.to_owned(), look::tenue())
            } else {
                (value.to_owned(), look::tinta())
            };
            text(shown)
                .font(font)
                .size(size)
                .wrapping(Wrapping::None)
                .color(fade(color, alpha))
                .into()
        }
    }
}

fn nombre<'a>(e: &'a Edicion, alpha: f32, open: bool) -> Element<'a, Message> {
    entrada(
        NOMBRE,
        &e.por_omision,
        &e.nombre,
        (UI_FONT, NAME_SIZE),
        Some((Message::EdNombre, Campo::Nombre, Message::EdGuardar)),
        alpha,
        open,
    )
}

/// El lema: el kanji, en la letra de las caras, y la frase.
fn lema<'a>(e: &'a Edicion, alpha: f32, open: bool) -> Element<'a, Message> {
    let kanji = e.kanji.map(String::from).unwrap_or_default();
    let kanji: Element<'a, Message> = if open {
        text_input(KANJI_PLACEHOLDER, &kanji)
            .id(KANJI)
            .on_input(|s| Message::EdKanji(s.chars().last()))
            .on_paste(|s| Message::EdKanjiPegado(s.chars().last()))
            .on_submit(Message::EdGuardar)
            .font(GHOST_FONT)
            .size(KANJI_SIZE)
            .padding(0)
            .style(move |_, _| campo_estilo(alpha))
            .into()
    } else {
        entrada(
            KANJI,
            KANJI_PLACEHOLDER,
            &kanji,
            (GHOST_FONT, KANJI_SIZE),
            None,
            alpha,
            open,
        )
    };
    row![
        container(kanji).width(KANJI_W),
        entrada(
            FRASE,
            FRASE_PLACEHOLDER,
            &e.frase,
            (UI_FONT, FRASE_SIZE),
            Some((Message::EdFrase, Campo::Frase, Message::EdGuardar)),
            alpha,
            open,
        ),
    ]
    .spacing(LEMA_GAP)
    .align_y(Center)
    .into()
}

/// Las tres pestañas sobre su raya; la elegida en tinta y subrayada (`.t[aria-selected]`). Sin caja: encima, su letra
/// sube de `apagado` a `suave`, y la elegida no se enciende y se cruza en `MEDIO`; su raya de tinta cambia de golpe.
/// Mientras la hoja se va, no responden.
fn pestanas<'a>(e: &Edicion, alpha: f32, open: bool, reducir: bool) -> Element<'a, Message> {
    let advance = crate::font::advance(
        &cosmic_text::FamilyOwned::Name(crate::look::UI_FONT_NAME.into()),
        UI_SIZE,
    );
    let tabs = PESTANAS.into_iter().map(|(p, label)| {
        let on = e.pestana == p;
        let under = fade(look::tinta(), if on { alpha } else { 0.0 });
        let tab = column![
            container(
                text(label)
                    .font(UI_FONT)
                    .size(UI_SIZE)
                    .wrapping(Wrapping::None)
            )
            .height(TAB_H - 1.0)
            .align_y(Center),
            container(space())
                .width(label.chars().count() as f32 * advance)
                .height(1.0)
                .style(move |_| container::Style::default().background(under)),
        ];
        // Sin caja, ni encima ni presionada: la pestaña es su letra y su raya.
        let mut estilo = tocable::opcion(nada(), look::apagado(), look::suave()).sin_realce();
        estilo.presionado.fondo = nada();
        Element::new(
            Tocable::new(tab, estilo)
                .elegida(tocable::quieto(nada(), nada(), look::tinta()), on)
                .alfa(alpha)
                .on_press(Some(Message::EdPestana(p)))
                .inerte(!open)
                .reducir(reducir),
        )
    });
    let edge = fade(look::linea_suave(), alpha);
    stack![
        column![
            space().height(TAB_H - 1.0),
            container(space())
                .width(Fill)
                .height(1.0)
                .style(move |_| container::Style::default().background(edge)),
        ]
        .width(Fill),
        row(tabs).spacing(TAB_GAP),
    ]
    .into()
}

/// Lo de la pestaña elegida.
fn contenido<'a>(e: &'a Edicion, alpha: f32, open: bool, reducir: bool) -> Element<'a, Message> {
    match e.pestana {
        PestanaCara::DelRepo => match &e.del_repo {
            None => nota(LEYENDO, look::tenue(), alpha),
            Some(None) => nota(SIN_IMAGEN, look::apagado(), alpha),
            Some(Some((ruta, cara))) => {
                let on = matches!(e.cara, None | Some(Cara::Repo));
                row![tile(
                    cara,
                    ruta.clone(),
                    on,
                    Message::EdCara(Cara::Repo),
                    alpha,
                    open,
                    reducir
                )]
                .into()
            }
        },
        PestanaCara::Bushido => {
            let tiles: Vec<Element<'a, Message>> = BUSHIDO
                .iter()
                .zip(ROMAJI)
                .zip(&e.mosaico)
                .map(|((&k, romaji), cara)| {
                    let on = e.cara == Some(Cara::Kanji(k));
                    tile(
                        cara,
                        romaji.to_owned(),
                        on,
                        Message::EdCara(Cara::Kanji(k)),
                        alpha,
                        open,
                        reducir,
                    )
                })
                .collect();
            let mut filas = column![].spacing(TILE_GAP);
            let mut tiles = tiles.into_iter();
            loop {
                let fila: Vec<_> = tiles.by_ref().take(COLS).collect();
                if fila.is_empty() {
                    break;
                }
                filas = filas.push(row(fila).spacing(TILE_GAP));
            }
            filas.into()
        }
        PestanaCara::TuImagen => {
            let mut c = column![campo(
                RUTA_LABEL,
                entrada(
                    RUTA,
                    RUTA_PLACEHOLDER,
                    &e.ruta,
                    (UI_FONT, FRASE_SIZE),
                    Some((Message::EdRuta, Campo::Ruta, Message::EdAbrirRuta)),
                    alpha,
                    open,
                ),
                alpha,
            )]
            .spacing(FIELD_GAP);
            if e.ilegible {
                c = c.push(nota(ILEGIBLE, look::peligro(), alpha));
            }
            let frame = fade(look::linea_suave(), alpha);
            c.push(
                container(nota(SUELTA, look::apagado(), alpha))
                    .width(Fill)
                    .height(DROP_H)
                    .align_x(Center)
                    .align_y(Center)
                    .style(move |_| container::Style::default().border(borde(frame))),
            )
            .into()
        }
    }
}

/// El ancho de «Automático»: su rótulo, `AUTO_PAD` a cada lado y su borde.
fn auto_w() -> f32 {
    let advance = crate::font::advance(
        &cosmic_text::FamilyOwned::Name(crate::look::UI_FONT_NAME.into()),
        LABEL_SIZE,
    );
    (AUTOMATICO.chars().count() as f32 * advance + 2.0 * AUTO_PAD + 2.0).ceil()
}

/// Las filas del grabado del panel del proyecto: su rótulo y, debajo, «Automático» y las quince miniaturas en dos filas;
/// la elegida con el borde marcado (`look::linea_fuerte`), que cambia de golpe, y las demás con el suave. Cada una se
/// enciende como una `opcion` y encoge como un renglón; la elegida no se enciende y se cruza en `MEDIO`. La letra de
/// «Automático» va sin color: toma la del estado. Mientras la hoja se va, no responden.
fn grabados<'a>(e: &Edicion, alpha: f32, open: bool, reducir: bool) -> Element<'a, Message> {
    let marco = |on: bool| {
        fade(
            if on {
                look::linea_fuerte()
            } else {
                look::linea_suave()
            },
            alpha,
        )
    };
    let elegir = |body: container::Container<'a, Message>, g: Option<Grabado>| {
        Element::new(
            Tocable::new(body, grande_sin_elegir())
                .elegida(grande_elegida(), e.grabado == g)
                .alfa(alpha)
                .on_press(Some(Message::EdGrabado(g)))
                .inerte(!open)
                .reducir(reducir),
        )
    };
    let auto_edge = marco(e.grabado.is_none());
    let auto = container(
        text(AUTOMATICO)
            .font(UI_FONT)
            .size(LABEL_SIZE)
            .wrapping(Wrapping::None),
    )
    .padding([0.0, AUTO_PAD])
    .width(auto_w())
    .height(THUMB + 2.0)
    .align_y(Center)
    .style(move |_| container::Style::default().border(borde(auto_edge)));
    let mut filas = vec![row![elegir(auto, None)].spacing(THUMB_GAP)];
    for (i, g) in TODOS.into_iter().enumerate() {
        let edge = marco(e.grabado == Some(g));
        let mini = container(
            image(g.handle_en(look::tinta()))
                .width(THUMB)
                .height(THUMB)
                .content_fit(ContentFit::Contain)
                .opacity(alpha),
        )
        .padding(1.0)
        .style(move |_| container::Style::default().border(borde(edge)));
        if i >= PRIMERA && (i - PRIMERA).is_multiple_of(POR_FILA) {
            filas.push(row![].spacing(THUMB_GAP));
        }
        let fila = filas.pop().expect("hay una");
        filas.push(fila.push(elegir(mini, Some(g))));
    }
    column![
        space().height(SOBRA),
        column![
            rotulo(GRABADO_LABEL, alpha),
            column(filas.into_iter().map(Element::from)).spacing(THUMB_GAP)
        ]
        .spacing(FIELD_GAP)
    ]
    .into()
}

/// Una línea de la letra de la interfaz.
fn nota<'a>(s: &'static str, color: Color, alpha: f32) -> Element<'a, Message> {
    text(s)
        .font(UI_FONT)
        .size(UI_SIZE)
        .wrapping(Wrapping::None)
        .color(fade(color, alpha))
        .into()
}

/// Una cara que se elige (`.tile`): la cara tramada y su rótulo debajo; la elegida con el marco y el rótulo en tinta,
/// que cambian de golpe. Se enciende como una `opcion` y encoge como un renglón; la elegida no se enciende y se cruza en
/// `MEDIO`. El rótulo sin elegir va sin color y toma la letra del estado; el de la elegida, `negro` sobre su pie de
/// tinta. Mientras la hoja se va, no responde.
fn tile<'a>(
    cara: &Tramada,
    label: String,
    on: bool,
    elegir: Message,
    alpha: f32,
    open: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let soft = fade(look::linea_suave(), alpha);
    let (edge, fill) = if on {
        (fade(look::tinta(), alpha), Some(fade(look::tinta(), alpha)))
    } else {
        (soft, None)
    };
    let rotulo = text(label)
        .font(UI_FONT)
        .size(LABEL_SIZE)
        .wrapping(Wrapping::None);
    let pie = container(if on {
        rotulo.color(fade(look::negro(), alpha))
    } else {
        rotulo
    })
    .width(Fill)
    .height(TILE_LABEL_H)
    .align_x(Center)
    .align_y(Center)
    .style(move |_| container::Style {
        background: fill.map(Into::into),
        ..container::Style::default()
    });
    let body = container(column![
        image(cara.en_tinta())
            .width(TILE)
            .height(TILE)
            .filter_method(FilterMethod::Nearest)
            .opacity(alpha),
        container(space())
            .width(Fill)
            .height(1.0)
            .style(move |_| container::Style::default().background(soft)),
        pie,
    ])
    .padding(1.0)
    .width(TILE + 2.0)
    .height(TILE_H)
    .style(move |_| container::Style::default().border(borde(edge)));
    Element::new(
        Tocable::new(body, grande_sin_elegir())
            .elegida(grande_elegida(), on)
            .alfa(alpha)
            .on_press(Some(elegir))
            .inerte(!open)
            .reducir(reducir),
    )
}

/// Un grabado o una cara sin elegir: sin borde propio (el marco lo dibuja la pieza), la letra en `apagado` y `suave`
/// encima, y encoge como un renglón: 0.97 sobre 100 px movería el borde 1.5 px.
fn grande_sin_elegir() -> tocable::Estilo {
    tocable::opcion(nada(), look::apagado(), look::suave()).encoge(ENCOGE_RENGLON)
}

/// El grabado o la cara elegida: no se enciende, con la letra en tinta, y encoge como un renglón.
fn grande_elegida() -> tocable::Estilo {
    tocable::quieto(nada(), nada(), look::tinta()).encoge(ENCOGE_RENGLON)
}

/// Lo que no se ve: sin fondo o sin borde.
fn nada() -> Color {
    fade(look::tinta(), 0.0)
}

/// Un borde recto de 1 px.
fn borde(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 0.0.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use iced::keyboard::key::{Code, Physical};
    use iced::keyboard::{self, Key, Location, Modifiers};
    use iced::{Point, Size, mouse, window};

    use super::*;
    use crate::bindings::{Action, Bindings, Os};
    use crate::caras::tests::{disk_png, ghost_font_installed};
    use crate::caras::{FACE_PX, Tramador, tramar_genericas};
    use crate::finder::Does;
    use crate::header::tests::{px, render};
    use crate::lados::Lado;
    use crate::layers::Layer;
    use crate::look::{ALZADO, LENTO};
    use crate::proyecto::nombre_por_omision;
    use crate::proyecto::tests::TempDir;
    use crate::proyectos::Lema;
    use crate::tab_life::tests::with_projects;
    use crate::tema::Tema;

    fn repo_id(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from(format!("/x/{name}")))
    }

    /// La hoja de `id` abierta, con `id` el proyecto activo.
    fn abierta(id: &ProyectoId) -> App {
        let mut app = with_projects(&[("t1", id)], 0);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::NombreYCara));
        app
    }

    fn edicion(app: &App) -> &Edicion {
        app.edicion.as_ref().expect("la hoja")
    }

    fn guardado(app: &App, id: &ProyectoId) -> crate::proyectos::Proyecto {
        app.proyectos
            .todos
            .iter()
            .find(|p| &p.id == id)
            .cloned()
            .expect("en la lista")
    }

    #[test]
    fn saving_changes_name_motto_and_face() {
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        // El riel ya tenía su cara pedida.
        app.tramador = Some(Tramador::nuevo());
        let _ = app.pedir_caras();
        let antes = app.caras_pedidas[&id];
        let _ = app.update(Message::EdNombre("Guarda".into()));
        let _ = app.update(Message::EdKanji(Some('鍔')));
        let _ = app.update(Message::EdFrase("que nada espere".into()));
        let _ = app.update(Message::EdCara(Cara::Kanji('勇')));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(app.layers.top(), None, "guardar cierra la hoja");
        let p = guardado(&app, &id);
        assert_eq!(p.nombre.as_deref(), Some("Guarda"));
        assert_eq!(app.proyectos.nombre(&id), "Guarda");
        // La cara es un kanji: el del lema se iguala al de la cara (spec 4.2).
        assert_eq!(
            p.lema,
            Some(Lema {
                kanji: Some('勇'),
                frase: "que nada espere".into()
            })
        );
        assert_eq!(p.cara, Some(Cara::Kanji('勇')));
        assert!(app.proyectos_changed, "la lista se manda a guardar");
        // El riel la vuelve a tramar: se pidió otra vez, y la vieja no la pisa.
        assert!(app.caras_pedidas[&id] > antes);
        assert_eq!(app.caras.get(&id), Some(&None));
    }

    /// La esquina de arriba a la izquierda, con su borde, de cada miniatura del grabado, en el orden de `TODOS`:
    /// las `PRIMERA` primeras a la derecha de «Automático», y las demás en las filas de abajo, desde su orilla.
    fn miniaturas(app: &App) -> Vec<(f32, f32)> {
        let ts = crate::panel_proyecto::tests::textos(app);
        let rotulo = crate::panel_proyecto::tests::donde(&ts, GRABADO_LABEL);
        let auto = crate::panel_proyecto::tests::donde(&ts, AUTOMATICO);
        let (x0, y0) = (auto.x - AUTO_PAD, rotulo.y + LABEL_H + FIELD_GAP);
        let paso = THUMB + 2.0 + THUMB_GAP;
        (0..TODOS.len())
            .map(|i| {
                if i < PRIMERA {
                    (x0 + auto_w() + THUMB_GAP + i as f32 * paso, y0)
                } else {
                    let (fila, col) = ((i - PRIMERA) / POR_FILA, (i - PRIMERA) % POR_FILA);
                    (x0 + col as f32 * paso, y0 + (1 + fila) as f32 * paso)
                }
            })
            .collect()
    }

    #[test]
    fn choosing_a_grabado_saves_it() {
        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        assert_eq!(edicion(&app).grabado, None, "sin elegir: automático");
        let _ = app.update(Message::Frame(app.now + LENTO));
        // Un clic de verdad en la miniatura de Séneca, bajo las pestañas de la cara.
        let at = app.nyc_rect();
        let minis = miniaturas(&app);
        let orilla = at.x + at.w - 1.0 - PAD_X;
        for (g, (x, _)) in TODOS.iter().zip(&minis) {
            assert!(x + THUMB + 2.0 <= orilla, "{g:?} cabe en la hoja");
        }
        let i = TODOS.iter().position(|g| *g == Grabado::Seneca).unwrap();
        let (x, fila_y) = minis[i];
        crate::sheet_spec::tests::click(
            &mut app,
            iced::Point::new(x + THUMB / 2.0, fila_y + THUMB / 2.0),
        );
        assert_eq!(edicion(&app).grabado, Some(Grabado::Seneca));
        // La elegida lleva el borde marcado; las otras, el suave.
        let pixels = render(app.view(), Size::new(app.window.width, app.window.height));
        let borde = px(&pixels, app.window.width, x, fila_y + THUMB / 2.0);
        let otra = px(
            &pixels,
            app.window.width,
            x + THUMB + 2.0 + THUMB_GAP,
            fila_y + THUMB / 2.0,
        );
        let luz = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        assert!(luz(borde) > luz(otra), "{borde:?} {otra:?}");
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).grabado, Some(Grabado::Seneca));
        assert_eq!(app.proyectos.grabado(&id), Grabado::Seneca);
        // Al volver a abrirla, la hoja la trae elegida.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).grabado, Some(Grabado::Seneca));
    }

    #[test]
    fn every_grabado_can_be_chosen() {
        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let _ = app.update(Message::Frame(app.now + LENTO));
        let minis = miniaturas(&app);
        for (g, (x, y)) in TODOS.into_iter().zip(minis) {
            crate::sheet_spec::tests::click(
                &mut app,
                iced::Point::new(x + 1.0 + THUMB / 2.0, y + 1.0 + THUMB / 2.0),
            );
            assert_eq!(edicion(&app).grabado, Some(g), "un clic en {g:?}");
            let _ = app.update(Message::EdGuardar);
            assert_eq!(guardado(&app, &id).grabado, Some(g));
            assert_eq!(app.proyectos.grabado(&id), g);
            let _ = app.update(Message::EditarProyecto(id.clone()));
            let _ = app.update(Message::Frame(app.now + LENTO));
            assert_eq!(edicion(&app).grabado, Some(g), "{g:?} vuelve elegido");
        }
    }

    #[test]
    fn the_thumbnails_follow_the_theme() {
        crate::palette::tests::space_mono();
        // En papel, la tinta es oscura: en hueso casi no se verían.
        let timbre = crate::tema::tests::tema("timbre");
        let _hueso = crate::look::tests::poner(timbre);
        let mut app = abierta(&repo_id("tsuba"));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let w = app.window.width;
        let pixels = render(app.view(), Size::new(w, app.window.height));
        for ((x, y), g) in miniaturas(&app).into_iter().zip(TODOS) {
            // Sin el borde de la miniatura, que también va en el color del tema.
            let oscuros = (0..THUMB as usize * THUMB as usize)
                .map(|i| (i % THUMB as usize, i / THUMB as usize))
                .filter(|&(i, j)| px(&pixels, w, x + 2.0 + i as f32, y + 2.0 + j as f32)[0] < 150)
                .count();
            assert!(oscuros > 50, "{g:?}: {oscuros}");
        }
    }

    #[test]
    fn the_two_rows_of_grabados_overlap_nothing() {
        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.nyc_rect();
        assert_eq!(at.h, H, "la hoja entera cabe en la ventana");
        let ts = crate::panel_proyecto::tests::textos(&app);
        let rotulo = crate::panel_proyecto::tests::donde(&ts, GRABADO_LABEL);
        // Arriba, lo más alto de las pestañas: los dos renglones de kanji de «Bushidō».
        let kanji = at.y + 1.0 + RIGHT_TOP + TAB_H + GAP_R + 2.0 * TILE_H + TILE_GAP;
        assert!(rotulo.y >= kanji + GAP_R, "{} {kanji}", rotulo.y);
        // Abajo, los botones.
        let botones = at.y + at.h - 1.0 - RIGHT_BOTTOM - BUTTON_H;
        let minis = miniaturas(&app);
        let fondo = minis
            .iter()
            .map(|(_, y)| y + THUMB + 2.0)
            .fold(0.0, f32::max);
        assert!(fondo + GAP_R <= botones + 0.5, "{fondo} {botones}");
        let guardar = crate::panel_proyecto::tests::donde(&ts, GUARDAR);
        assert!(guardar.y >= botones, "{} {botones}", guardar.y);
    }

    /// Con la vista de `app` en una ventana de `size`: la rueda del ratón sobre `sobre`, `dy` px (negativo, hacia
    /// abajo), y luego un clic en `p`, los dos en el mismo árbol de widgets, para que el clic caiga donde quedó el
    /// `scrollable`. Devuelve lo que mandan los widgets.
    fn rueda_y_clic(app: &mut App, size: Size, sobre: Point, dy: f32, p: Point) -> Vec<Message> {
        use iced::Rectangle;
        use iced::advanced::layout::Limits;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell, clipboard};

        let _ = app.update(Message::Frame(app.now + LENTO));
        let renderer = crate::header::tests::headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let rueda = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        };
        let mut messages = Vec::new();
        for (ev, cursor) in [
            (rueda, sobre),
            (mouse::Event::CursorMoved { position: p }, p),
            (mouse::Event::ButtonPressed(mouse::Button::Left), p),
            (mouse::Event::ButtonReleased(mouse::Button::Left), p),
        ] {
            let mut shell = Shell::new(&mut messages);
            element.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(ev),
                Layout::new(&node),
                mouse::Cursor::Available(cursor),
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &Rectangle::with_size(size),
            );
        }
        messages
    }

    #[test]
    fn a_short_window_scrolls_the_sheet_and_keeps_its_buttons() {
        use crate::panel_proyecto::tests::{donde, textos};
        use crate::sheet_spec::tests::click_in;

        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        // La pestaña más alta, «Bushidō», en una ventana cuyo cuerpo mide 560 px de alto, como la de una laptop chica:
        // la hoja no cabe.
        let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
        let size = Size::new(app.window.width, app.window.height - app.body().h + 560.0);
        let _ = app.update(Message::Window(window::Event::Resized(size)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert_eq!(app.body().h, 560.0);
        let at = app.nyc_rect();
        assert!(at.h < H, "{at:?}");
        let vista = at.h - 2.0 - PIE_H;
        let fondo_vista = at.y + 1.0 + vista;

        // «Guardar», en el pie de la hoja y a la vista.
        let ts = textos(&app);
        let guardar = donde(&ts, GUARDAR);
        assert!(guardar.y >= fondo_vista, "{guardar:?} {fondo_vista}");
        assert!(
            guardar.y + guardar.height <= at.y + at.h,
            "{guardar:?} {at:?}"
        );
        let pixels = render(app.view(), size);
        let g = (guardar.x, guardar.y, guardar.width, guardar.height);
        assert!(inked(&pixels, size.width, g), "«Guardar» se ve");
        // Nada se pinta fuera de la hoja: debajo de ella, hasta el borde de la ventana, nada con tinta.
        let debajo = at.y + at.h + 1.0;
        assert!(
            !inked(
                &pixels,
                size.width,
                (at.x, debajo, at.w, size.height - debajo)
            ),
            "algo se sale de la hoja"
        );

        // La fila de abajo queda bajo el pie: sin la rueda, un clic en su primera miniatura no la elige. La primera, para no
        // caer sobre los botones del pie.
        let (x, y) = miniaturas(&app)[PRIMERA];
        let ultimo = Point::new(x + 1.0 + THUMB / 2.0, y + 1.0 + THUMB / 2.0);
        // Su orilla de arriba, que todavía cae dentro de la hoja.
        let bajo_el_pie = Point::new(ultimo.x, y + 1.0 + 4.0);
        assert!(bajo_el_pie.y > fondo_vista, "{bajo_el_pie:?} {fondo_vista}");
        assert!(bajo_el_pie.y < at.y + at.h, "{bajo_el_pie:?} {at:?}");
        click_in(&mut app, bajo_el_pie, size);
        assert_eq!(edicion(&app).grabado, None);
        // Con la rueda, lo de arriba baja hasta el fondo y la fila queda a la vista: un clic la elige.
        let corrido = ARRIBA_H - vista;
        let sobre = Point::new(at.x + at.w / 2.0, at.y + at.h / 2.0);
        let en_vista = Point::new(ultimo.x, ultimo.y - corrido);
        assert!(en_vista.y + THUMB / 2.0 <= fondo_vista, "{en_vista:?}");
        for m in rueda_y_clic(&mut app, size, sobre, -1e6, en_vista) {
            let _ = app.update(m);
        }
        assert_eq!(edicion(&app).grabado, Some(TODOS[PRIMERA]));
        // «Guardar», con un clic de verdad, lo guarda.
        click_in(
            &mut app,
            Point::new(
                guardar.x + guardar.width / 2.0,
                guardar.y + guardar.height / 2.0,
            ),
            size,
        );
        assert_eq!(guardado(&app, &id).grabado, Some(TODOS[PRIMERA]));
        assert_eq!(app.proyectos.grabado(&id), TODOS[PRIMERA]);
    }

    /// El renglón `y` de la columna de la derecha de la hoja `at`, en `pixels` de una ventana de `ancho`.
    fn renglon_derecho(pixels: &[u8], ancho: f32, at: Rect, y: f32) -> Vec<[u8; 3]> {
        let x0 = at.x + 1.0 + LEFT_W + 1.0;
        (x0 as usize..(at.x + at.w - 1.0) as usize)
            .map(|x| px(pixels, ancho, x as f32, y))
            .collect()
    }

    /// Si en los renglones `ys` de la columna de la derecha hay tinta: algún canal de más de 60.
    fn con_tinta(pixels: &[u8], ancho: f32, at: Rect, ys: std::ops::RangeInclusive<i32>) -> bool {
        ys.flat_map(|y| renglon_derecho(pixels, ancho, at, y as f32))
            .any(|p| p.iter().any(|&c| c > 60))
    }

    #[test]
    fn the_sheet_fades_its_bottom_while_there_is_more() {
        use crate::dossier::DESVANECE;
        use crate::dossier::tests::{casi, pinta_tras_rueda};

        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
        let size = Size::new(app.window.width, app.window.height - app.body().h + 560.0);
        let _ = app.update(Message::Window(window::Event::Resized(size)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.nyc_rect();
        // El último renglón de lo que hace scroll, sobre el pie.
        let ultimo = at.y + at.h - 1.0 - PIE_H - 1.0;
        let ultimo_i = ultimo as i32;

        // Al abrir, con las miniaturas debajo: el último renglón ya es `ALZADO`, y arriba de la franja hay tinta.
        let pixels = render(app.view(), size);
        let abajo = renglon_derecho(&pixels, size.width, at, ultimo);
        let fuera = abajo.iter().filter(|&&p| !casi(p, ALZADO)).count();
        assert_eq!(fuera, 0, "px del último renglón que no son el fondo");
        let arriba = ultimo_i - DESVANECE as i32 - 6;
        assert!(con_tinta(&pixels, size.width, at, arriba..=arriba + 4));
        // Corrida hasta el final, nada se funde: las miniaturas de abajo se ven en los cuatro últimos renglones (los dos
        // de abajo son su borde y su margen), donde con la franja ya casi no quedaría nada.
        let sobre = Point::new(at.x + at.w / 2.0, at.y + at.h / 2.0);
        let al_final = pinta_tras_rueda(app.view(), size, sobre, -1e6);
        assert!(con_tinta(
            &al_final,
            size.width,
            at,
            ultimo_i - 3..=ultimo_i
        ));

        // En la ventana de siempre la hoja cabe: tampoco se funde.
        let _ = app.update(Message::Window(window::Event::Resized(
            crate::sheet_spec::tests::WINDOW,
        )));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.nyc_rect();
        assert_eq!(at.h, H);
        let ultimo = (at.y + at.h - 1.0 - PIE_H - 1.0) as i32;
        let pixels = render(app.view(), crate::sheet_spec::tests::WINDOW);
        let ancho = crate::sheet_spec::tests::WINDOW.width;
        assert!(con_tinta(&pixels, ancho, at, ultimo - 3..=ultimo));
    }

    #[test]
    fn automatico_clears_it() {
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        app.proyectos
            .cambiar(&id, None, None, None, Some(Grabado::Casco), None);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).grabado, Some(Grabado::Casco));
        let _ = app.update(Message::EdGrabado(None));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).grabado, None);
        assert_eq!(
            app.proyectos.grabado(&id),
            crate::grabados::por_nombre("tsuba")
        );
    }

    #[test]
    fn an_empty_name_goes_back_to_the_default() {
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        app.proyectos.tocar(&id, Some("javi/tsuba".into()), 10);
        app.proyectos
            .cambiar(&id, Some("Otro".into()), None, None, None, None);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).nombre, "Otro");
        let _ = app.update(Message::EdNombre("  ".into()));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).nombre, None);
        assert_eq!(
            app.proyectos.nombre(&id),
            nombre_por_omision(&id, Some("javi/tsuba"))
        );
        // Sin tocar el nombre, el de siempre tampoco se fija: sigue al `origin`.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).nombre, "javi/tsuba");
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).nombre, None);
    }

    #[test]
    fn face_and_motto_share_their_kanji() {
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let _ = app.update(Message::EdCara(Cara::Kanji('勇')));
        let _ = app.update(Message::EdKanji(Some('義')));
        let _ = app.update(Message::EdFrase("x".into()));
        let _ = app.update(Message::EdGuardar);
        let lema = guardado(&app, &id).lema.expect("con lema");
        assert_eq!(lema.kanji, Some('勇'));
        // Sin kanji en el lema, no se le pone el de la cara; y un lema vacío no se guarda.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).kanji, Some('勇'));
        let _ = app.update(Message::EdKanji(None));
        let _ = app.update(Message::EdFrase(String::new()));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).lema, None);
        // La cara del repo, en un repo sin imagen, es el kanji de su nombre (tsuba → 鍔): el lema toma ese (R21).
        let guardar_con =
            |app: &mut App, cara: Option<Cara>, imagen: Option<Option<(PathBuf, Tramada)>>| {
                let _ = app.update(Message::EditarProyecto(id.clone()));
                if let Some(cara) = cara {
                    let _ = app.update(Message::EdCara(cara));
                }
                if let Some(imagen) = imagen {
                    let _ = app.update(Message::EdDelRepo(id.clone(), imagen));
                }
                let _ = app.update(Message::EdKanji(Some('義')));
                let _ = app.update(Message::EdGuardar);
                guardado(app, &id).lema.and_then(|l| l.kanji)
            };
        assert_eq!(
            guardar_con(&mut app, Some(Cara::Repo), Some(None)),
            Some('鍔')
        );
        // Con una imagen en el repo, la cara no es un kanji: el lema guarda el suyo.
        let imagen = (PathBuf::from("/x/tsuba/.github/icon.png"), generica('仁'));
        assert_eq!(
            guardar_con(&mut app, Some(Cara::Repo), Some(Some(imagen))),
            Some('義')
        );
        // Mientras no se sabe si el repo trae imagen, tampoco se iguala.
        assert_eq!(guardar_con(&mut app, Some(Cara::Repo), None), Some('義'));
    }

    #[test]
    fn the_automatic_face_shares_its_kanji_too() {
        // Sin cara elegida y sin imagen en el repo, la cara es el kanji del nombre o, si no tiene, uno genérico.
        let id = repo_id("dotfiles");
        let mut app = abierta(&id);
        assert_eq!(edicion(&app).cara, None);
        let _ = app.update(Message::EdDelRepo(id.clone(), None));
        let _ = app.update(Message::EdKanji(Some('鍔')));
        let _ = app.update(Message::EdGuardar);
        let generico = crate::caras::kanji_generico("dotfiles");
        assert_ne!(generico, '鍔');
        assert_eq!(
            guardado(&app, &id).lema.and_then(|l| l.kanji),
            Some(generico)
        );
        // Con el nombre que se guarda: «Tsuba» se traduce.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdDelRepo(id.clone(), None));
        let _ = app.update(Message::EdNombre("Tsuba".into()));
        let _ = app.update(Message::EdKanji(Some('義')));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).lema.and_then(|l| l.kanji), Some('鍔'));
    }

    #[test]
    fn pasting_into_the_motto_kanji_works_with_cmd() {
        use crate::palette::tests::Ui;

        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, KANJI), "el campo del kanji toma el foco");
        ui.copiar("鍔");
        let cmd = Modifiers::COMMAND;
        ui.send(&mut app, keyboard::Event::ModifiersChanged(cmd));
        ui.send(
            &mut app,
            keyboard::Event::KeyPressed {
                key: Key::Character("v".into()),
                modified_key: Key::Character("v".into()),
                physical_key: Physical::Code(Code::KeyV),
                location: Location::Standard,
                modifiers: cmd,
                text: None,
                repeat: false,
            },
        );
        assert_eq!(edicion(&app).kanji, Some('鍔'));
    }

    #[test]
    fn a_dropped_image_becomes_the_face() {
        let tmp = TempDir::new();
        let png = tmp.dir("img").join("cara.png");
        std::fs::write(&png, disk_png(48)).unwrap();
        let id = repo_id("tsuba");
        let mut app = abierta(&id);
        let soltar = |app: &mut App| {
            app.update(Message::Window(window::Event::FileDropped(png.clone())))
                .units()
        };
        // En otra pestaña, soltar no hace nada.
        assert_eq!(soltar(&mut app), 0);
        assert_eq!(edicion(&app).ruta, "");
        // En «Tu imagen»: la ruta va al campo y la imagen se trama en un hilo.
        let _ = app.update(Message::EdPestana(PestanaCara::TuImagen));
        assert_eq!(soltar(&mut app), 1);
        assert_eq!(edicion(&app).ruta, png.display().to_string());
        assert_eq!(edicion(&app).cara, None, "hasta que vuelve del hilo");
        // Lo que vuelve del hilo: la vista, con tinta, y la cara elegida.
        let pedido = edicion(&app).pedido;
        let llega = vista(pedido, png.clone());
        let Message::EdVista(_, _, Some(t)) = &llega else {
            panic!("sin vista: {llega:?}");
        };
        assert!(t.alfa.iter().any(|&a| a != 0), "con tinta");
        let _ = app.update(llega);
        assert!(edicion(&app).vista.is_some());
        assert_eq!(edicion(&app).cara, Some(Cara::Imagen(png.clone())));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).cara, Some(Cara::Imagen(png.clone())));
        // Sin la hoja, soltar no hace nada.
        assert_eq!(soltar(&mut app), 0);
    }

    #[test]
    fn an_unreadable_image_says_so() {
        let tmp = TempDir::new();
        let txt = tmp.dir("img").join("notas.txt");
        std::fs::write(&txt, "hola").unwrap();
        let png = tmp.dir("img").join("cara.png");
        std::fs::write(&png, disk_png(48)).unwrap();
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        app.proyectos
            .cambiar(&id, None, None, Some(Cara::Kanji('仁')), None, None);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdPestana(PestanaCara::TuImagen));
        // Una ruta escrita y Enter: se trama en un hilo.
        let _ = app.update(Message::EdRuta(txt.display().to_string()));
        assert_eq!(app.update(Message::EdAbrirRuta).units(), 1);
        let pedido = edicion(&app).pedido;
        let _ = app.update(vista(pedido, txt.clone()));
        assert!(edicion(&app).ilegible);
        assert_eq!(
            edicion(&app).cara,
            Some(Cara::Kanji('仁')),
            "la cara no cambia"
        );
        assert_eq!(ILEGIBLE, "No pude leer esa imagen");
        // Escribir otra ruta quita el aviso.
        let _ = app.update(Message::EdRuta(png.display().to_string()));
        assert!(!edicion(&app).ilegible);
        // Lo que vuelve de un pedido anterior se descarta.
        let _ = app.update(Message::EdAbrirRuta);
        let _ = app.update(vista(pedido, png.clone()));
        assert_eq!(edicion(&app).cara, Some(Cara::Kanji('仁')));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(guardado(&app, &id).cara, Some(Cara::Kanji('仁')));
    }

    /// ⌘E (Ctrl+Shift+E en Linux) con el cajón arriba.
    fn cmd_e(app: &mut App) {
        let modifiers = match app.os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL | Modifiers::SHIFT,
        };
        let _ = app.update(Message::Key(keyboard::Event::KeyPressed {
            key: Key::Character("e".into()),
            modified_key: Key::Character("e".into()),
            physical_key: Physical::Code(Code::KeyE),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }));
        let _ = app.update(Message::Key(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
    }

    #[test]
    fn sueltas_is_not_editable() {
        let a = repo_id("a");
        let mut app = with_projects(&[("s", &ProyectoId::Sueltas), ("a1", &a)], 0);
        let editar = |app: &App| {
            app.finder_entries()
                .into_iter()
                .filter(|e| matches!(e.does, Does::NombreYCara(_)))
                .collect::<Vec<_>>()
        };
        // Con «Sueltas» activo, la acción no está, y pedirla no abre nada.
        assert!(editar(&app).is_empty());
        let _ = app.update(Message::EditarProyecto(ProyectoId::Sueltas));
        assert_eq!(app.layers.top(), None);
        // Con un repo activo, sí: con su nombre, y elegirla abre su hoja.
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let acciones = editar(&app);
        assert_eq!(acciones.len(), 1);
        assert_eq!(acciones[0].title, "Nombre y cara del proyecto");
        assert_eq!(acciones[0].detail, "a");
        assert_eq!(acciones[0].does, Does::NombreYCara(a.clone()));
        let _ = app.action(Action::Find);
        app.palette.found = crate::finder::find(&acciones, "");
        app.palette.chosen = 0;
        let _ = app.update(Message::PaletteChoose);
        assert_eq!(app.layers.top(), Some(&Layer::NombreYCara));
        assert_eq!(edicion(&app).id, a);
        let _ = app.update(Message::CloseLayer);
        // En el cajón, ⌘E sobre el proyecto elegido abre su hoja; sobre una suelta, nada.
        for os in [Os::Mac, Os::Linux] {
            app.os = os;
            app.bindings = Bindings::new(os);
            let _ = app.action(Action::Cajon);
            assert_eq!(app.cajon.chosen, 0, "el primero es A");
            cmd_e(&mut app);
            assert_eq!(app.layers.top(), Some(&Layer::NombreYCara), "{os:?}");
            let _ = app.update(Message::CloseLayer);
            let _ = app.action(Action::Cajon);
            let suelta = crate::cajon::renglones(&crate::cajon::filas(&app, ""))
                .len()
                .checked_sub(1)
                .unwrap();
            app.cajon.chosen = suelta;
            cmd_e(&mut app);
            assert_eq!(app.layers.top(), Some(&Layer::Cajon), "{os:?}");
            let _ = app.update(Message::CloseLayer);
        }
    }

    /// La hoja de la prueba de dibujo: «tsuba», con las caras genéricas y la pestaña «Bushidō».
    fn drawn() -> App {
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        // Con este tamaño la hoja cae donde el renderer de las pruebas no recorta los cuadros (ver `face_at`).
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            1212.0, 804.0,
        ))));
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdKanji(Some('勇')));
        let _ = app.update(Message::EdFrase("que nada espere".into()));
        let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
        let _ = app.update(Message::EdCara(Cara::Kanji('勇')));
        let _ = app.update(Message::Frame(app.now + LENTO));
        app
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` tiene un canal de más de 60: texto o una línea marcada, no la hoja.
    fn inked(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                px(pixels, width, col as f32, row as f32)
                    .iter()
                    .any(|&c| c > 60)
            })
        })
    }

    /// La cara `t` dibujada en una imagen con su esquina en (`x`, `y`) y cada px de `t` en `scale` × `scale`: tinta
    /// donde `t` la lleva, y el mismo fondo donde no. Mira el centro de cada cuadro.
    ///
    /// El renderer de las pruebas (iced_tiny_skia 0.14.1, raster.rs:69-70) pone una imagen ampliada en múltiplos de su
    /// escala: su esquina cae en `floor(x / scale) * scale`. El de la Mac (wgpu) la pone en `x`.
    fn face_at(pixels: &[u8], width: f32, (x, y): (f32, f32), scale: f32, t: &Tramada, what: &str) {
        let (x, y) = ((x / scale).floor() * scale, (y / scale).floor() * scale);
        let side = FACE_PX as usize;
        let (mut ink, mut empty) = (None, None);
        for fy in 0..side {
            for fx in 0..side {
                let seen = px(
                    pixels,
                    width,
                    x + (fx as f32 + 0.5) * scale,
                    y + (fy as f32 + 0.5) * scale,
                );
                let slot = if t.alfa[fy * side + fx] != 0 {
                    &mut ink
                } else {
                    &mut empty
                };
                assert_eq!(
                    *slot.get_or_insert(seen),
                    seen,
                    "{what}: pixel ({fx}, {fy})"
                );
            }
        }
        assert!(
            ink.is_some() && empty.is_some() && ink != empty,
            "{what}: {ink:?} {empty:?}"
        );
    }

    fn generica(k: char) -> Tramada {
        tramar_genericas()
            .into_iter()
            .find(|(g, _)| *g == k)
            .expect("genérica")
            .1
    }

    #[test]
    fn the_sheet_draws_like_the_mock() {
        crate::palette::tests::space_mono();
        ghost_font_installed();
        let app = drawn();
        let w = app.window.width;
        let pixels = render(app.view(), Size::new(w, app.window.height));
        let at = app.nyc_rect();
        assert_eq!(at.w, W);
        let advance = app.ui_advance * LABEL_SIZE / crate::look::UI_SIZE;
        // A la izquierda, la cara grande: la del kanji elegido, cada px en 15 × 15.
        let (lx, ly) = (at.x + 1.0 + PAD_X, at.y + 1.0 + LEFT_TOP);
        face_at(
            &pixels,
            w,
            (lx + 1.0, ly + 1.0),
            BIG / FACE_PX as f32,
            &generica('勇'),
            "la cara grande",
        );
        // Debajo, «Nombre» y «Lema».
        let nombre_y = ly + BIG + 2.0 + GAP_L;
        let lema_y = nombre_y + LABEL_H + FIELD_GAP + NAME_H + GAP_L;
        for (label, y) in [(NOMBRE_LABEL, nombre_y), (LEMA_LABEL, lema_y)] {
            let text_w = label.chars().count() as f32 * advance;
            assert!(inked(&pixels, w, (lx, y, text_w, LABEL_H)), "{label}");
            assert!(
                !inked(&pixels, w, (lx + text_w + 4.0, y, 40.0, LABEL_H)),
                "{label}: nada después"
            );
        }
        // A la derecha, las tres pestañas, en fila.
        let rx = at.x + 1.0 + LEFT_W + 1.0 + PAD_X;
        let ty = at.y + 1.0 + RIGHT_TOP;
        let mut x = rx;
        for (_, label) in PESTANAS {
            let tab_w = label.chars().count() as f32 * app.ui_advance;
            assert!(inked(&pixels, w, (x, ty, tab_w, TAB_H - 1.0)), "{label}");
            x += tab_w + TAB_GAP;
        }
        // En «Bushidō», los ocho kanji en mosaico, cada uno tramado, de cuatro en cuatro.
        let y0 = ty + TAB_H + GAP_R;
        for (i, k) in BUSHIDO.into_iter().enumerate() {
            let (col, fila) = ((i % COLS) as f32, (i / COLS) as f32);
            let tile = (
                rx + col * (TILE + 2.0 + TILE_GAP) + 1.0,
                y0 + fila * (TILE_H + TILE_GAP) + 1.0,
            );
            face_at(
                &pixels,
                w,
                tile,
                TILE / FACE_PX as f32,
                &generica(k),
                &k.to_string(),
            );
        }
    }

    #[test]
    fn an_open_sheet_retints_its_faces() {
        use crate::header::tests::is;

        crate::palette::tests::space_mono();
        ghost_font_installed();
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let pedido = edicion(&app).pedido;
        let tuya = Some(generica('仁'));
        let _ = app.update(Message::EdVista(pedido, PathBuf::from("/x/a.png"), tuya));
        let del_repo = (PathBuf::from("/x/tsuba/icon.png"), generica('忍'));
        let _ = app.update(Message::EdDelRepo(id.clone(), Some(del_repo)));
        let (w, at) = (app.window.width, app.nyc_rect());
        // Con la hoja ya entera, el centro de un px con tinta de `t`, dibujada en (`x`, `y`) a `scale`, como la mira
        // `face_at`.
        let tinta_en = |app: &mut App, (x, y): (f32, f32), scale: f32, t: &Tramada| {
            let _ = app.update(Message::Frame(app.now + LENTO));
            let pixels = render(app.view(), Size::new(w, app.window.height));
            let side = FACE_PX as usize;
            let i = t.alfa.iter().position(|&a| a != 0).expect("con tinta");
            let en = |o: f32, f: usize| (o / scale).floor() * scale + (f as f32 + 0.5) * scale;
            px(&pixels, w, en(x, i % side), en(y, i / side))
        };
        let grande = (at.x + 2.0 + PAD_X, at.y + 2.0 + LEFT_TOP);
        let tile = (
            at.x + 1.0 + LEFT_W + 1.0 + PAD_X + 1.0,
            at.y + 1.0 + RIGHT_TOP + TAB_H + GAP_R + 1.0,
        );
        let (a_grande, a_tile) = (BIG / FACE_PX as f32, TILE / FACE_PX as f32);
        // La hoja sigue abierta mientras cambia el tema: las cuatro fuentes de sus caras lo siguen.
        for t in [Tema::hueso(), crate::tema::tests::tema("aztlan")] {
            let _hueso = crate::look::tests::poner(t);
            let _ = app.update(Message::EdPestana(PestanaCara::DelRepo));
            let seen = tinta_en(&mut app, grande, a_grande, &generica('仁'));
            assert!(is(seen, t.tinta), "tu imagen, en grande: {seen:?}");
            let seen = tinta_en(&mut app, tile, a_tile, &generica('忍'));
            assert!(is(seen, t.tinta), "la del repo: {seen:?}");
            let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
            let seen = tinta_en(&mut app, tile, a_tile, &generica('道'));
            assert!(is(seen, t.tinta), "Bushidō: {seen:?}");
            // Sin cara elegida, en grande va la de ahora.
            let elegida = app.edicion.as_mut().unwrap().cara.take();
            let actual = cara_de(&app, &id).clone();
            let seen = tinta_en(&mut app, grande, a_grande, &actual);
            assert!(is(seen, t.tinta), "la de ahora: {seen:?}");
            app.edicion.as_mut().unwrap().cara = elegida;
        }
    }

    fn lado(id: &str) -> LadoId {
        LadoId(id.into())
    }

    /// Una app en español que conoce el lado «Personal», con `tabs` pestañas de `id` (sus paneles, desde el 100).
    fn con_personal(id: &ProyectoId, tabs: usize) -> App {
        let nombres: Vec<String> = (0..tabs).map(|n| format!("t{n}")).collect();
        let tabs: Vec<(&str, &ProyectoId)> = nombres.iter().map(|n| (n.as_str(), id)).collect();
        let mut app = with_projects(&tabs, 0);
        app.lang = "es";
        app.lados.otros.push(Lado {
            id: lado("personal"),
            nombre: "Personal".into(),
            kanji: '私',
        });
        app
    }

    /// Abre en `app` el panel `id`, un `cat` que no se va, en el lado `en`.
    fn panel(app: &mut App, id: crate::grid::PaneId, en: Option<LadoId>) {
        let size = app.grid_size(app.body());
        let cat = tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec!["-c".into(), "exec cat".into()],
        };
        app.spawn(id, size, None, Some(cat), en).unwrap();
    }

    fn dice(app: &App, s: &str) -> bool {
        crate::panel_proyecto::tests::textos(app)
            .iter()
            .any(|(t, _)| t.contains(s))
    }

    #[test]
    fn choosing_a_side_saves_it() {
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).lado, None, "nace en el de por omisión");
        let _ = app.update(Message::EdLado(Some(lado("personal"))));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(app.proyectos.lado(&id), Some(&lado("personal")));
        assert_eq!(app.lado_de(&id), Some(lado("personal")));
        // Otra vez abierta, la hoja parte del lado guardado; guardar sin tocarlo no lo borra.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).lado, Some(lado("personal")));
        let _ = app.update(Message::EdNombre("Guarda".into()));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(app.proyectos.lado(&id), Some(&lado("personal")));
        // Y volver al de por omisión lo quita.
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdLado(None));
        let _ = app.update(Message::EdGuardar);
        assert_eq!(app.proyectos.lado(&id), None);
    }

    /// La suma de los canales de un px: cuánta luz tiene.
    fn luz(p: [u8; 3]) -> u32 {
        p.iter().map(|&c| u32::from(c)).sum()
    }

    /// El px más claro de `[x, x + w) × [y, y + h)`.
    fn lo_mas_claro(pixels: &[u8], ancho: f32, (x, y, w, h): (f32, f32, f32, f32)) -> [u8; 3] {
        let mut claro = [0; 3];
        for fila in y as usize..(y + h) as usize {
            for col in x as usize..(x + w) as usize {
                let p = px(pixels, ancho, col as f32, fila as f32);
                if luz(p) > luz(claro) {
                    claro = p;
                }
            }
        }
        claro
    }

    #[test]
    fn the_name_and_face_choices_answer_with_time() {
        use std::time::{Duration, Instant};

        use crate::header::tests::is;
        use crate::look::sobre;
        use crate::tocable::tests::{Viva, mano};
        use crate::tocable::{FONDO_ENCIMA, FONDO_PRESION};

        crate::palette::tests::space_mono();
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdPestana(PestanaCara::Bushido));
        let _ = app.update(Message::EdGrabado(Some(TODOS[0])));
        let e = edicion(&app);
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let (negro, tinta) = (Color::BLACK, look::tinta());
        let mano_en = |v: &Viva<'_>, p: Point| mano(v, mouse::Cursor::Available(p));

        // El lado, dos lado a lado: el de por omisión, elegido, a la izquierda, y «Personal» a la derecha. Un px de cada
        // uno, en su margen, lejos de la letra.
        let size = Size::new(300.0, 120.0);
        let arriba = LABEL_H + FIELD_GAP + 1.0;
        let mitad = (size.width - 2.0 - 1.0) / 2.0;
        let personal = Point::new(1.0 + mitad + 1.0 + 4.0, arriba + 4.0);
        let omision = Point::new(5.0, arriba + 4.0);
        let lados = || Element::from(column(super::lado(e, &app.lados, "es", 1.0, true, false)));
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let mut v = Viva::de(lados(), size);
        let [reposo, medio, lit] = v.llega(personal, t0);
        assert_eq!(mano_en(&v, personal), mouse::Interaction::Pointer);
        // Sin elegir: encima, el fondo de tinta al 6 % en `MEDIO`, y a la mitad entre los dos.
        assert!(is(en(&reposo, personal), negro));
        let seis = sobre(tinta, FONDO_ENCIMA, negro);
        assert!(is(en(&lit, personal), seis), "{:?}", en(&lit, personal));
        assert!(luz(en(&reposo, personal)) < luz(en(&medio, personal)));
        assert!(luz(en(&medio, personal)) < luz(en(&lit, personal)));
        // El elegido es la pastilla: lleno de tinta, y encima, de claro.
        let mut v = Viva::de(lados(), size);
        let [reposo, _, lit] = v.llega(omision, t0);
        assert!(
            is(en(&reposo, omision), tinta),
            "{:?}",
            en(&reposo, omision)
        );
        assert!(
            is(en(&lit, omision), look::claro()),
            "{:?}",
            en(&lit, omision)
        );
        assert_eq!(mano_en(&v, omision), mouse::Interaction::Pointer);

        // Las pestañas: «DEL REPO», sin elegir, y tras ella «BUSHIDŌ», la elegida.
        let size = Size::new(600.0, TAB_H);
        let adv = app.ui_advance;
        let del_w = 8.0 * adv;
        let (bushido_x, bushido_w) = (del_w + TAB_GAP, 7.0 * adv);
        let del = Point::new(del_w / 2.0, (TAB_H - 1.0) / 2.0);
        let en = |p: &[u8], x: f32, y: f32| px(p, size.width, x, y);
        let mut v = Viva::de(pestanas(e, 1.0, true, false), size);
        let [reposo, medio, lit] = v.llega(del, t0);
        assert_eq!(mano_en(&v, del), mouse::Interaction::Pointer);
        // Encima, su letra sube de `apagado` a `suave` en `MEDIO`, sin caja.
        let letra = |p: &[u8]| lo_mas_claro(p, size.width, (0.0, 0.0, del_w, TAB_H - 1.0));
        let (q, m, l) = (letra(&reposo), letra(&medio), letra(&lit));
        assert!(luz(q) < luz(m) && luz(m) < luz(l), "{q:?} {m:?} {l:?}");
        let suave = look::suave().into_rgba8();
        assert!(
            l.iter().zip(suave).all(|(&a, b)| a.abs_diff(b) <= 8),
            "{l:?} contra {suave:?}"
        );
        assert!(is(en(&lit, 1.0, 1.0), negro), "sin caja");
        // La elegida conserva su raya de tinta; bajo la otra queda la línea suave de todas.
        let raya = TAB_H - 1.0;
        let linea = sobre(look::linea_suave(), look::linea_suave().a, negro);
        for p in [&reposo, &lit] {
            assert!(is(en(p, bushido_x + bushido_w / 2.0, raya), tinta));
            assert!(is(en(p, del_w / 2.0, raya), linea));
        }

        // El grabado: «Automático», sin elegir, y la primera miniatura, la elegida.
        let fila = SOBRA + LABEL_H + FIELD_GAP;
        let size = Size::new(800.0, fila + 2.0 * (THUMB + 2.0 + THUMB_GAP));
        let en = |p: &[u8], x: f32, y: f32| px(p, size.width, x, y);
        let auto = Point::new(4.0, fila + 4.0);
        let mut v = Viva::de(grabados(e, 1.0, true, false), size);
        let [_, _, lit] = v.llega(auto, t0);
        assert_eq!(mano_en(&v, auto), mouse::Interaction::Pointer);
        assert!(
            is(en(&lit, auto.x, auto.y), seis),
            "{:?}",
            en(&lit, auto.x, auto.y)
        );
        // Presionado, al 16 % en `RAPIDO`.
        let p = v.aprieta(auto, t0 + ms(500));
        let dieciseis = sobre(tinta, FONDO_PRESION, negro);
        assert!(
            is(en(&p, auto.x, auto.y), dieciseis),
            "{:?}",
            en(&p, auto.x, auto.y)
        );
        // La elegida conserva su marco `linea_fuerte`, también encima.
        let x0 = auto_w() + THUMB_GAP;
        let y = fila + (THUMB + 2.0) / 2.0;
        let mini = Point::new(x0 + (THUMB + 2.0) / 2.0, y);
        let mut v = Viva::de(grabados(e, 1.0, true, false), size);
        let [reposo, _, lit] = v.llega(mini, t0);
        let fuerte = sobre(look::linea_fuerte(), look::linea_fuerte().a, negro);
        assert!(is(en(&reposo, x0, y), fuerte), "{:?}", en(&reposo, x0, y));
        assert!(is(en(&lit, x0, y), fuerte), "{:?}", en(&lit, x0, y));
        // Presionada, encoge como un renglón (`ENCOGE_RENGLON`): su orilla se corre ¼ de px, y queda más en su px que en
        // el de adentro. Con `ENCOGE`, ¾ de px, sería al revés; sin encoger, el de adentro quedaría negro.
        let p = v.aprieta(mini, t0 + ms(500));
        let (orilla, adentro) = (en(&p, x0, y), en(&p, x0 + 1.0, y));
        assert!(
            luz(orilla) < luz(en(&reposo, x0, y)) && luz(orilla) > luz(adentro) && luz(adentro) > 0,
            "{orilla:?} {adentro:?}"
        );

        // Las caras: «Dō» sin elegir y «Gi», la elegida, a su derecha.
        let (dos, gi) = (generica('道'), generica('義'));
        let caras = row![
            tile(
                &dos,
                "Dō".into(),
                false,
                Message::EdCara(Cara::Kanji('道')),
                1.0,
                true,
                false
            ),
            tile(
                &gi,
                "Gi".into(),
                true,
                Message::EdCara(Cara::Kanji('義')),
                1.0,
                true,
                false
            ),
        ]
        .spacing(TILE_GAP);
        let size = Size::new(2.0 * (TILE + 2.0) + TILE_GAP, TILE_H);
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let pie = TILE + 2.0 + TILE_LABEL_H / 2.0;
        let sin_elegir = Point::new(4.0, pie);
        let mut v = Viva::de(caras.into(), size);
        let [_, _, lit] = v.llega(sin_elegir, t0);
        assert_eq!(mano_en(&v, sin_elegir), mouse::Interaction::Pointer);
        assert!(is(en(&lit, sin_elegir), seis), "{:?}", en(&lit, sin_elegir));
        let p = v.aprieta(sin_elegir, t0 + ms(500));
        assert!(
            is(en(&p, sin_elegir), dieciseis),
            "{:?}",
            en(&p, sin_elegir)
        );
        // La elegida conserva su marco y su pie de tinta, también encima.
        let x0 = TILE + 2.0 + TILE_GAP;
        let (marco, lleno) = (Point::new(x0, TILE / 2.0), Point::new(x0 + 4.0, pie));
        let caras = row![
            tile(
                &dos,
                "Dō".into(),
                false,
                Message::EdCara(Cara::Kanji('道')),
                1.0,
                true,
                false
            ),
            tile(
                &gi,
                "Gi".into(),
                true,
                Message::EdCara(Cara::Kanji('義')),
                1.0,
                true,
                false
            ),
        ]
        .spacing(TILE_GAP);
        let mut v = Viva::de(caras.into(), size);
        let [reposo, _, lit] = v.llega(lleno, t0);
        for p in [&reposo, &lit] {
            assert!(is(en(p, marco), tinta), "{:?}", en(p, marco));
            assert!(is(en(p, lleno), tinta), "{:?}", en(p, lleno));
        }
    }

    #[test]
    fn cancelling_keeps_the_side() {
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdLado(Some(lado("personal"))));
        let _ = app.update(Message::CloseLayer);
        assert_eq!(app.proyectos.lado(&id), None);
        // Con la hoja cerrada, elegir no hace nada.
        let _ = app.update(Message::EdLado(None));
        assert_eq!(edicion(&app).lado, Some(lado("personal")));
    }

    #[test]
    fn open_terminals_are_counted() {
        let id = repo_id("tsuba");
        let otro = repo_id("otro");
        let mut app = con_personal(&id, 2);
        app.tabs.push(crate::tabs::Tab::new(300, otro.clone()));
        crate::tab_life::tests::ready(&mut app);
        // Dos paneles del proyecto en el de por omisión, y uno de otro proyecto, que no cuenta.
        panel(&mut app, 100, None);
        panel(&mut app, 101, None);
        panel(&mut app, 300, None);
        // Alta, para que la hoja quepa entera con su aviso.
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            1212.0, 1400.0,
        ))));
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert_eq!(edicion(&app).siguen, 0);
        let sin_aviso = app.nyc_rect().h;
        let _ = app.update(Message::EdLado(Some(lado("personal"))));
        assert_eq!(edicion(&app).siguen, 2);
        let (fuerte, resto) = aviso(edicion(&app), &app.lados, app.lang).expect("el aviso");
        assert_eq!(fuerte, "2 terminales siguen en Trabajo.");
        assert_eq!(
            resto,
            "Se quedan como están hasta que las cierres; las nuevas abren en Personal. La memoria y las \
             conversaciones de este proyecto están en los dos lados."
        );
        // El aviso ocupa su lugar: la hoja crece y ya no lo tapa nada.
        assert!(app.nyc_rect().h > sin_aviso, "{sin_aviso}");
        // Volver al lado de antes: nada cambia, no hay aviso.
        let _ = app.update(Message::EdLado(None));
        assert_eq!(edicion(&app).siguen, 0);
        assert_eq!(aviso(edicion(&app), &app.lados, app.lang), None);
        assert_eq!(app.nyc_rect().h, sin_aviso);
    }

    #[test]
    fn a_removed_side_counts_as_different() {
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 2);
        app.proyectos
            .cambiar(&id, None, None, None, None, Some(lado("personal")));
        crate::tab_life::tests::ready(&mut app);
        panel(&mut app, 100, Some(lado("personal")));
        panel(&mut app, 101, Some(lado("personal")));
        // Uno volvió de la sesión con un lado que ya no está en la lista.
        app.panes.get_mut(&101).unwrap().lado = Some(lado("quitado"));
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdLado(None));
        assert_eq!(edicion(&app).siguen, 2);
        let (fuerte, resto) = aviso(edicion(&app), &app.lados, app.lang).expect("el aviso");
        assert_eq!(fuerte, "2 terminales siguen en Personal.");
        assert!(resto.contains("las nuevas abren en Trabajo."), "{resto}");
        // Con uno solo, en singular.
        app.edicion.as_mut().unwrap().siguen = 1;
        let (fuerte, resto) = aviso(edicion(&app), &app.lados, app.lang).expect("el aviso");
        assert_eq!(fuerte, "1 terminal sigue en Personal.");
        assert!(
            resto.starts_with("Se queda como está hasta que la cierres;"),
            "{resto}"
        );
        // En inglés.
        let (fuerte, _) = aviso(edicion(&app), &app.lados, "en").expect("el aviso");
        assert_eq!(fuerte, "1 terminal is still on Personal.");
    }

    #[test]
    fn a_renamed_default_side_shows_its_name() {
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        app.lados.omision.nombre = "Oficina".into();
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert!(dice(&app, "公 Oficina"));
        assert!(!dice(&app, "Trabajo"));
        app.lados.omision.nombre = String::new();
        assert!(dice(&app, "公 Trabajo"));
        app.lang = "en";
        assert!(dice(&app, "公 Work"));
    }

    #[test]
    fn two_sides_are_two_buttons_more_are_a_list() {
        use crate::panel_proyecto::tests::{donde, textos};
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let ts = textos(&app);
        assert!(ts.iter().any(|(t, _)| t == "LADO"), "{ts:?}");
        let (a, b) = (donde(&ts, "公 Trabajo"), donde(&ts, "私 Personal"));
        assert_eq!(a.y, b.y, "lado a lado");
        assert!(a.x < b.x);
        // Debajo del lema.
        assert!(a.y > donde(&ts, LEMA_LABEL).y);
        app.lados.otros.push(Lado {
            id: lado("casa"),
            nombre: "Casa".into(),
            kanji: '家',
        });
        let ts = textos(&app);
        let (a, b, c) = (
            donde(&ts, "公 Trabajo"),
            donde(&ts, "私 Personal"),
            donde(&ts, "家 Casa"),
        );
        assert!(a.y < b.y && b.y < c.y, "uno debajo del otro");
        assert_eq!(a.x, b.x);
    }

    #[test]
    fn no_sides_no_control() {
        let id = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &id)], 0);
        app.lang = "es";
        let _ = app.update(Message::EditarProyecto(id.clone()));
        assert!(dice(&app, NOMBRE_LABEL));
        assert!(!dice(&app, "LADO"));
        assert!(!dice(&app, "cuenta del lado"));
        assert_eq!(app.nyc_rect().h, H.min(app.body().h));
    }

    #[test]
    fn sueltas_has_no_side() {
        let mut app = con_personal(&ProyectoId::Sueltas, 1);
        let _ = app.update(Message::EditarProyecto(ProyectoId::Sueltas));
        assert_eq!(app.layers.top(), None);
        assert!(app.edicion.is_none());
        let _ = app.update(Message::EdLado(Some(lado("personal"))));
        assert!(app.edicion.is_none());
        assert!(!dice(&app, "LADO"));
    }

    #[test]
    fn codex_stays_hidden_while_it_is() {
        let id = repo_id("tsuba");
        let mut app = con_personal(&id, 1);
        crate::tab_life::tests::ready(&mut app);
        panel(&mut app, 100, None);
        let _ = app.update(Message::EditarProyecto(id.clone()));
        let _ = app.update(Message::EdLado(Some(lado("personal"))));
        for lang in ["es", "en"] {
            app.lang = lang;
            let ts = crate::panel_proyecto::tests::textos(&app);
            let pista = if lang == "es" {
                "Claude entra con la cuenta del lado. Vale para las terminales que abras después."
            } else {
                "Claude signs in with the side's account. It applies to the terminals you open next."
            };
            assert_eq!(
                ts.iter().any(|(t, _)| t == pista),
                !crate::lados::MOSTRAR_CODEX,
                "{lang}: {ts:?}"
            );
            let (fuerte, resto) = aviso(edicion(&app), &app.lados, lang).expect("el aviso");
            let codex = ts.iter().any(|(t, _)| t.contains("Codex"))
                || fuerte.contains("Codex")
                || resto.contains("Codex");
            assert_eq!(codex, crate::lados::MOSTRAR_CODEX, "{lang}: {ts:?}");
        }
    }

    /// Dibuja la hoja de `drawn` y la guarda en PNG en `TSUBA_HOJA_PNG`, para compararla a ojo con el boceto:
    /// `TSUBA_HOJA_PNG=hoja.png cargo test -p tsuba paints_the_sheet -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_sheet() {
        let out = std::env::var("TSUBA_HOJA_PNG").expect("falta TSUBA_HOJA_PNG");
        crate::palette::tests::space_mono();
        ghost_font_installed();
        let app = drawn();
        let pixels = render(app.view(), Size::new(app.window.width, app.window.height));
        ::image::save_buffer(
            out,
            &pixels,
            app.window.width as u32,
            app.window.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
