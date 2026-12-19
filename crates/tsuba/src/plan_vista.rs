//! La tarjeta del plan que corre un agente, arriba a la derecha (bocetos `plan-del-agente.html` y, la lista de lo que
//! falta, `plan-lo-que-falta.html`): la tarea que corre, las que faltan, las hechas y por qué está parado. La manda un
//! plugin para cada panel (`FromPlugin::PlanCard`); cómo se ve la de cada plan es de la app, y es la misma en todas las
//! pestañas.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{Column, Row, column, container, opaque, pin, row, space, stack, text};
use iced::{Background, Center, Color, Element, Fill, Padding, Point, Rectangle, Size};
use tsuba_plugin::{BlockedKind, PlanCard, PlanDone, PlanTask, RunState, Stuck};

use crate::agentes_vista::{self, a_medias, alto_del_bloque, bloque, quietos};
use crate::app::{App, Message};
use crate::chrome::{FOOT, RAIL};
use crate::dossier::{
    ROTULO, con_halo_fuerte, con_halo_heredado, enmascarado, fantasma, lamina_de, linea, raya,
    rotulo,
};
use crate::grabados::Grabado;
use crate::grid::PaneId;
use crate::header::{cells, cortar, text_width};
use crate::icons::{girado, icon};
use crate::idioma::t;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE};
use crate::panel_vista::{cortado, placa_estilo};
use crate::salir::AlVolver;
use crate::status::desde;
use crate::taisho_vista::llave;
use crate::tocable::{self, Aspecto, Estilo, Tocable};

// Las medidas del boceto.

/// La tarjeta (`.plan`): su ancho, dónde va desde la derecha (la orilla, o el explorador) y desde arriba, y lo que deja
/// libre sobre la barra.
const W: f32 = 320.0;
const DERECHA: f32 = 22.0;
const ARRIBA: f32 = 54.0;
const ABAJO: f32 = 10.0;
/// El margen de sus textos y el ancho que les queda, sin el borde.
pub(crate) const MARGEN: f32 = 16.0;
const ADENTRO: f32 = W - 2.0;
const ROOM: f32 = ADENTRO - 2.0 * MARGEN;
/// El rótulo con «–» y «×» (`.cabeza`): su alto y la letra de los dos.
const CABEZA: f32 = 26.0;
const CTL: f32 = 12.0;
/// La caja de «–» y «×» (`.ctl`, pieza 9), lo que las separa (`.par`) y lo que se sale del renglón del rótulo, a la
/// derecha y abajo, centrada en él: cuelga sobre lo de arriba del nombre.
const CAJA: f32 = 24.0;
const CAJA_GAP: f32 = 6.0;
const CAJA_FUERA: f32 = (CAJA - CTL) / 2.0;
/// El nombre (`.titulo`): su letra, su alto, lo de arriba y lo que lo separa de la cuenta, y la letra de esta.
const NOMBRE: f32 = 22.0;
const NOMBRE_H: f32 = 23.0;
const NOMBRE_TOP: f32 = 8.0;
const NOMBRE_GAP: f32 = 10.0;
const CUENTA: f32 = 13.0;
/// La rama y desde cuándo (`.sub`).
const SUB: f32 = 12.0;
const SUB_TOP: f32 = 5.0;
/// Lo que miden los tres: el rótulo, el nombre y lo que va bajo él.
pub(crate) const CABECERA_H: f32 = CABEZA + NOMBRE_TOP + NOMBRE_H + SUB_TOP + SUB;
/// La raya con su nodo (`.tiempo`): su alto, lo de arriba y lo de abajo, el grosor del tramo hecho y el nodo.
const RAYA_H: f32 = 14.0;
const RAYA_TOP: f32 = 12.0;
const RAYA_BOTTOM: f32 = 10.0;
const TRAMO: f32 = 3.0;
pub(crate) const NODO: f32 = 7.0;
/// El grosor del contorno de un punto hueco (`anillo`).
const ANILLO: f32 = 1.5;
/// La tarea que corre (`.actual`): su alto, su margen por fuera y por dentro, su letra, la de su tiempo, lo que separa
/// sus partes, lo que mide «//», su punto y su radio.
const ACTUAL_H: f32 = 32.0;
const ACTUAL_X: f32 = 6.0;
const ACTUAL_PAD: f32 = 10.0;
pub(crate) const TITULO: f32 = 12.5;
pub(crate) const TITULO_H: f32 = 16.0;
pub(crate) const VALOR: f32 = 11.0;
pub(crate) const GAP: f32 = 8.0;
const MARCA_W: f32 = 18.0;
const PUNTO: f32 = 6.0;
const ACTUAL_RADIO: f32 = 6.0;
/// Las líneas en ámbar de abajo (`.origen`): lo de arriba, su alto y cuántas caben.
const AVISO_TOP: f32 = 8.0;
const AVISO_H: f32 = 14.0;
const AVISOS: usize = 2;
/// «AGENTES», «FALTAN» y «HECHAS» (`.sec`): lo de arriba, lo de abajo, lo que separa sus partes y lo que miden.
const SEC_TOP: f32 = 12.0;
const SEC_BOTTOM: f32 = 4.0;
const SEC_GAP: f32 = 10.0;
const TITULO_DE_LISTA: f32 = SEC_TOP + ROTULO + SEC_BOTTOM;
/// Un renglón de una hecha (`.hecha`) o de una que falta (`.fila`): su alto, el de su ✓ y lo menos que mide su línea.
const FILA_H: f32 = 24.0;
pub(crate) const CHECK: f32 = 14.0;
pub(crate) const CHECK_ICONO: f32 = 11.0;
pub(crate) const LINEA_MIN: f32 = 12.0;
/// «Solo la tarea actual» (`.pie-plan`): lo de arriba y lo de abajo. Sin él, lo de abajo se queda.
const PIE_TOP: f32 = 8.0;
const PIE_BOTTOM: f32 = 12.0;

/// El samurái detrás (`.arte`): lo que se sale por la derecha y por abajo, su alto y su opacidad. Encogida, su alto y
/// desde dónde va.
const ARTE: Grabado = Grabado::Kabuto;
const ARTE_FUERA: f32 = 34.0;
const ARTE_H: f32 = 300.0;
const ARTE_ALPHA: f32 = 0.3;
const ARTE_ENCOGIDA: [f32; 2] = [200.0, 62.0];
/// El kanji detrás (`.bk`): dónde y de qué tamaño.
pub(crate) const KANJI: char = '計';
const BK: [f32; 3] = [-12.0, 40.0, 190.0];

/// Desde cuántos segundos sin que el plan cambie, con su agente trabajando, se dice (Javier, 12-dic: 30 minutos; a
/// los 10 saldría en la mitad de las tareas).
const SIN_AVANCE: u64 = 30 * 60;

/// Cómo se ve la tarjeta de un plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vista {
    #[default]
    Completa,
    /// Solo la tarea que corre.
    Encogida,
    /// Escondida: la pastilla de la barra de abajo.
    Pastilla,
    /// Ni la pastilla, hasta que se pida. El tablero del taisho sí la deja mientras ofrece el mando
    /// (`App::taisho_en_la_barra`).
    Cerrada,
}

/// Cuántas se ven de una lista y cuántas no caben: de las hechas se ven las últimas; de las que faltan, las primeras.
#[derive(Clone, Copy, Default)]
struct Renglones {
    vistas: usize,
    ocultas: usize,
}

impl Renglones {
    /// De `n`, las que caben en `libre` px, con el renglón que dice cuántas no se ven. `None` si no cabe ninguna.
    fn en(n: usize, libre: f32) -> Option<Renglones> {
        let vistas = match (libre / FILA_H).max(0.0) as usize {
            r if r >= n => n,
            r if r >= 2 => r - 1,
            _ => return None,
        };
        Some(Renglones {
            vistas,
            ocultas: n - vistas,
        })
    }

    /// Lo menos que se ve de `n`.
    fn pocos(n: usize) -> Renglones {
        Renglones {
            vistas: 1,
            ocultas: n - 1,
        }
    }

    /// Lo que mide la lista con su título.
    fn alto(self) -> f32 {
        let filas = self.vistas + usize::from(self.ocultas > 0);
        TITULO_DE_LISTA + filas as f32 * FILA_H
    }
}

/// Lo que va bajo la tarea que corre. Las que faltan, cerradas, solo tienen su título: ningún renglón.
#[derive(Clone, Copy, Default)]
struct Listas {
    faltan: Option<Renglones>,
    hechas: Option<Renglones>,
}

/// La sección de los agentes (`agentes_vista.rs`), tras los avisos: si su bloque se ve y lo que mide, con su título.
#[derive(Clone, Copy)]
struct Agentes {
    abierta: bool,
    alto: f32,
    /// Lo que mide su bloque entero y cuánto se ve, de 0 a 1, mientras se abre o se cierra.
    bloque: f32,
    t: f32,
}

/// La tarjeta como va a verse.
struct Forma<'a> {
    card: &'a PlanCard,
    /// Encogida, ninguna.
    listas: Listas,
    /// Si la lista de las que faltan está abierta.
    abierta: bool,
    /// Si las hechas caben: se pueden esconder o mostrar.
    caben: bool,
    avisos: Vec<String>,
    /// Sin agentes ni hilo, ninguna.
    agentes: Option<Agentes>,
}

impl Forma<'_> {
    /// Lo que mide la tarjeta, con su borde.
    fn alto(&self) -> f32 {
        let agentes = self.agentes.map_or(0.0, |a| a.alto);
        alto(self.card, self.listas, self.avisos.len()) + agentes
    }
}

impl App {
    /// El plan de la pestaña activa: el del panel con foco y, si no tiene, el del primero que tenga.
    /// Con un tablero del taisho en la pestaña, ninguno, aunque el tablero esté escondido o cerrado.
    pub(crate) fn plan_a_la_vista(&self) -> Option<&PlanCard> {
        match self.taisho_a_la_vista() {
            Some(_) => None,
            None => self.de_la_pestana(&self.planes).map(|(_, card)| card),
        }
    }

    /// De lo que los plugins mandan por panel, lo de la pestaña activa y en qué panel está: lo del que tiene el foco
    /// y, si no tiene, lo del primero que tenga.
    pub(crate) fn de_la_pestana<'a, T>(
        &self,
        por_panel: &'a HashMap<PaneId, (String, T)>,
    ) -> Option<(PaneId, &'a T)> {
        let tab = self.tabs.get(self.active)?;
        std::iter::once(tab.focus)
            .chain(tab.root.leaves())
            .find_map(|id| por_panel.get(&id).map(|(_, card)| (id, card)))
    }

    /// Cómo se ve el plan o el tablero `id` en todas sus pestañas.
    pub(crate) fn vista_de_plan(&self, id: &str) -> Vista {
        self.vistas_de_plan.get(id).copied().unwrap_or_default()
    }

    /// Un clic en la tarea que corre: al panel de su agente. Si ya se cerró, nada.
    pub(crate) fn ir_al_agente(&mut self, pane: &str) {
        if let Some(id) = self.our_pane(pane) {
            self.go_to(id);
        }
    }

    /// El plan que va en la pastilla de la barra de abajo: el escondido, y el que no cabe ni encogido, para que no
    /// desaparezca sin aviso en una ventana chica.
    pub(crate) fn plan_en_la_barra(&self) -> Option<&PlanCard> {
        let card = self.plan_a_la_vista()?;
        let cerrada = self.vista_de_plan(&card.id) == Vista::Cerrada;
        (!cerrada && self.forma_del_plan().is_none()).then_some(card)
    }

    /// Cambia cómo se ve el plan `id`. Pedirlo completo cierra la capa abierta, que podría taparlo; el panel del
    /// proyecto fijo se queda, como con cualquier clic (`layers.rs`).
    pub(crate) fn ver_plan(&mut self, id: String, vista: Vista) {
        self.vistas_de_plan.insert(id, vista);
        if vista == Vista::Completa && !matches!(self.layers.top(), Some(Layer::Proyecto(_))) {
            self.layers.close(self.now);
        }
    }

    /// Abre o cierra la lista de lo que falta del plan `id`.
    pub(crate) fn alternar_faltan(&mut self, id: String) {
        if !self.faltan_abiertas.remove(&id) {
            self.faltan_abiertas.insert(id);
        }
    }

    /// Abre o cierra los agentes del plan `id`.
    pub(crate) fn alternar_agentes(&mut self, id: String) {
        let llave = agentes_vista::llave("agentes", &id);
        let antes = self.agentes_abiertos.remove(&id);
        if !antes {
            self.agentes_abiertos.insert(id);
        }
        let (now, reducir) = (self.now, self.reducir);
        self.agentes_mov.abrir(llave, antes, !antes, now, reducir);
    }

    /// Esconde el tablero o la tarjeta del plan de la pestaña; escondido, cerrado o sin lugar, lo trae completo.
    pub(crate) fn alternar_plan(&mut self) {
        let (id, se_ve) = if let Some(card) = self.taisho_a_la_vista() {
            (llave(card), self.tamano_del_tablero().is_some())
        } else if let Some(card) = self.plan_a_la_vista() {
            (card.id.clone(), self.forma_del_plan().is_some())
        } else {
            return;
        };
        let otra = if se_ve {
            Vista::Pastilla
        } else {
            Vista::Completa
        };
        self.ver_plan(id, otra);
    }

    /// La tarjeta, si se ve y cabe en la ventana.
    fn forma_del_plan(&self) -> Option<Forma<'_>> {
        let card = self.plan_a_la_vista()?;
        let vista = self.vista_de_plan(&card.id);
        if matches!(vista, Vista::Pastilla | Vista::Cerrada) {
            return None;
        }
        let agente = card.agent.as_deref().and_then(|p| self.our_pane(p));
        let volvio = agente.and_then(|id| self.al_volver.get(&id));
        let avisos = avisos(card, volvio, self.hora, self.ui_advance, self.lang);
        let libre = self.libre();
        // El título de los agentes siempre se ve: el resto es de lo demás.
        let titulo = if con_agentes(card) {
            TITULO_DE_LISTA
        } else {
            0.0
        };
        let libre_h = libre.height - titulo;
        if W > libre.width || alto(card, Listas::default(), avisos.len()) > libre_h {
            return None;
        }
        let listas = |abierta, bloque| caben(card, abierta, avisos.len(), libre_h, bloque);
        // Sin hechas que esconder no se encoge: no habría pie para regresarla.
        let encogida = vista == Vista::Encogida && listas(false, 0.0).hechas.is_some();
        let abierta = self.faltan_abiertas.contains(&card.id);
        let hoy = if encogida {
            Listas::default()
        } else {
            listas(abierta, 0.0)
        };
        // El bloque abierto entra con lo que dejan los avisos, la tarea y las que faltan; las hechas, con lo que sobre.
        let sin_hechas = alto(
            card,
            Listas {
                hechas: None,
                ..hoy
            },
            avisos.len(),
        );
        // Mientras se abre o se cierra, mide lo que se ve.
        let llave = agentes_vista::llave("agentes", &card.id);
        let es = self.agentes_abiertos.contains(&card.id);
        let t = self.agentes_mov.abierto(&llave, es, self.now);
        let bloque = (titulo > 0.0 && t > 0.0)
            .then(|| {
                let (agentes, hilo, abierto) = (&card.agents, &card.thread, self.abierto(&card.id));
                alto_del_bloque(agentes, hilo, &abierto, ROOM, self.ui_advance)
            })
            .filter(|b| sin_hechas + b <= libre_h);
        let listas = match bloque {
            Some(b) if !encogida => listas(abierta, b * t),
            _ => hoy,
        };
        let agentes = (titulo > 0.0).then_some(Agentes {
            abierta: bloque.is_some(),
            alto: titulo + bloque.map_or(0.0, |b| b * t),
            bloque: bloque.unwrap_or(0.0),
            t: if bloque.is_some() { t } else { 0.0 },
        });
        Some(Forma {
            card,
            listas,
            abierta,
            caben: encogida || listas.hechas.is_some(),
            avisos,
            agentes,
        })
    }

    pub(crate) fn plan_view(&self) -> Option<Element<'_, Message>> {
        let forma = self.forma_del_plan()?;
        Some(self.en_su_lugar(tarjeta(self, forma)))
    }

    /// Dónde está la tarjeta del plan o el tablero, que va en su lugar.
    pub(crate) fn tarjeta_rect(&self) -> Option<Rect> {
        let plan = self.forma_del_plan().map(|f| Size::new(W, f.alto()));
        plan.or_else(|| self.tamano_del_tablero()).map(|size| Rect {
            x: self.window.width - self.lado_de_la_pagina() - DERECHA - size.width,
            y: ARRIBA,
            w: size.width,
            h: size.height,
        })
    }

    /// Lo que le deja a la tarjeta o al tablero el panel de la terminal, que con el explorador abierto no llega a la
    /// orilla.
    pub(crate) fn libre(&self) -> Size {
        Size::new(
            self.window.width - self.lado_de_la_pagina() - RAIL - 2.0 * DERECHA,
            self.window.height - ARRIBA - FOOT - ABAJO,
        )
    }

    /// La tarjeta o el tablero, arriba a la derecha de la terminal: pegados a la orilla de la ventana, menos el
    /// explorador, y no en un lugar que dice `chrome`, como la barra de abajo (`App::view`). Se quedan con los clics que
    /// caen en ellos.
    pub(crate) fn en_su_lugar<'a>(&self, tarjeta: Element<'a, Message>) -> Element<'a, Message> {
        let derecha = self.lado_de_la_pagina() + DERECHA;
        container(opaque(tarjeta))
            .padding(Padding::ZERO.top(ARRIBA).right(derecha))
            .align_right(Fill)
            .into()
    }

    /// Si el mouse está sobre ella.
    pub(crate) fn sobre_el_plan(&self) -> bool {
        self.tarjeta_rect()
            .is_some_and(|r| crate::frame::contains(&r, self.pointer))
    }
}

/// La placa de `size`, con su borde: `fondo` detrás y `c` encima, cortados en la orilla.
pub(crate) fn placa<'a>(
    size: Size,
    fondo: Element<'a, Message>,
    c: Column<'a, Message>,
) -> Element<'a, Message> {
    let dentro = Size::new(size.width - 2.0, size.height - 2.0);
    container(
        stack![
            // Un `stack` no corta su primera capa.
            space(),
            fondo,
            c.width(dentro.width),
        ]
        .width(dentro.width)
        .height(dentro.height)
        .clip(true),
    )
    .padding(1)
    .width(size.width)
    .height(size.height)
    .clip(true)
    .style(|_| placa_estilo(1.0))
    .into()
}

/// Las hechas de verdad: las que no hay que arreglar.
pub(crate) fn hechas(card: &PlanCard) -> usize {
    card.finished.iter().filter(|d| !d.failed).count()
}

/// Si el plan terminó.
pub(crate) fn listo(card: &PlanCard) -> bool {
    hechas(card) >= card.total as usize
}

/// Si `card` tiene un bloque que abrir: sus agentes o su hilo.
pub(crate) fn con_agentes(card: &PlanCard) -> bool {
    !card.agents.is_empty() || !card.thread.is_empty()
}

/// Las listas que se ven en `libre` px de alto. Las que faltan solo salen si abiertas cabe alguna: el clic siempre hace
/// algo. Abiertas, dejan lugar para una hecha; si no hay para las dos, se ven ellas, que se pidieron con un clic. Las
/// hechas van tras el bloque de los agentes abierto, que mide `bloque`.
fn caben(card: &PlanCard, abierta: bool, avisos: usize, libre: f32, bloque: f32) -> Listas {
    let sobra = |faltan, hechas| libre - alto(card, Listas { faltan, hechas }, avisos);
    let titulo = Some(Renglones::default());
    let hay_hechas = hechas(card) > 0;
    let n = card.pending.len();
    let pocas = hay_hechas.then(|| Renglones::pocos(card.finished.len()));
    let faltan = Renglones::en(n, sobra(titulo, pocas))
        .or_else(|| Renglones::en(n, sobra(titulo, None)))
        .filter(|_| n > 0)
        .map(|r| if abierta { r } else { Renglones::default() });
    let hechas = hay_hechas
        .then(|| Renglones::en(card.finished.len(), sobra(faltan, titulo) - bloque))
        .flatten();
    Listas { faltan, hechas }
}

/// Lo que mide la tarjeta, con su borde.
fn alto(card: &PlanCard, Listas { faltan, hechas }: Listas, avisos: usize) -> f32 {
    let mut h = CABECERA_H + RAYA_TOP + RAYA_H + RAYA_BOTTOM;
    if card.current.is_some() {
        h += ACTUAL_H;
    }
    if avisos > 0 {
        h += AVISO_TOP + avisos as f32 * AVISO_H;
    }
    h += faltan.map_or(0.0, Renglones::alto) + hechas.map_or(0.0, Renglones::alto);
    // El pie cuenta se vea o no, para que quepa al volver; pero nunca sale con las que faltan al final.
    if faltan.is_none() || hechas.is_some() {
        h += PIE_TOP + ROTULO;
    }
    h + PIE_BOTTOM + 2.0
}

/// Las líneas en ámbar: desde cuándo espera su agente, la nota de la tarea detenida o cuánto lleva sin avanzar. Si el
/// agente sigue esperando lo mismo que cuando volvió la app (`volvio`), no se sabe desde cuándo, y no se dice.
fn avisos(
    card: &PlanCard,
    volvio: Option<&AlVolver>,
    hora: SystemTime,
    advance: f32,
    lang: &str,
) -> Vec<String> {
    // Entre dos tareas no hay renglón que diga qué espera: lo dice la línea.
    let que = |kind| {
        let entre = card.current.is_none();
        entre.then(|| que_espera(kind, lang))
    };
    match &card.stuck {
        Some(Stuck::Waiting { kind, .. })
            if volvio.is_some_and(|v| v.es(RunState::Blocked, *kind)) =>
        {
            que(*kind).into_iter().map(str::to_owned).collect()
        }
        Some(Stuck::Waiting { kind, since }) => {
            let hace = desde(*since, hora, lang);
            let desde = hace_en("desde-hace", "desde-ahora", &hace, lang);
            vec![match que(*kind) {
                None => desde,
                Some(que) => format!("{que} · {desde}"),
            }]
        }
        Some(Stuck::Note { text }) => partido(text, advance * VALOR / UI_SIZE, ROOM),
        None => {
            let ahora = hora.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let parado = card.working && ahora.saturating_sub(card.updated) >= SIN_AVANCE;
            if parado {
                let hace = desde(card.updated, hora, lang);
                vec![t(lang, "sin-avance").replace("{t}", &hace)]
            } else {
                Vec::new()
            }
        }
    }
}

pub(crate) fn que_espera(kind: BlockedKind, lang: &str) -> &'static str {
    let clave = match kind {
        BlockedKind::Permission => "permiso",
        BlockedKind::Auth => "sesion",
        BlockedKind::Question | BlockedKind::None => "respuesta",
    };
    t(lang, clave)
}

/// El texto de `clave` con cuánto hace, o el de `ahora` si acaba de pasar.
pub(crate) fn hace_en(clave: &'static str, ahora: &'static str, hace: &str, lang: &str) -> String {
    if hace == t(lang, "ahora") {
        t(lang, ahora).to_owned()
    } else {
        t(lang, clave).replace("{t}", hace)
    }
}

/// `texto` en hasta `AVISOS` renglones de `room` px, partido entre palabras; lo que sobra se corta con «…».
pub(crate) fn partido(texto: &str, advance: f32, room: f32) -> Vec<String> {
    let mut renglones: Vec<String> = Vec::new();
    for palabra in texto.split_whitespace() {
        if let Some(r) = renglones.last_mut() {
            let junto = format!("{r} {palabra}");
            if renglones.len() == AVISOS || text_width(cells(&junto), advance) <= room {
                *renglones.last_mut().expect("hay uno") = junto;
                continue;
            }
        }
        renglones.push(palabra.to_owned());
    }
    renglones.iter().map(|r| cortar(r, advance, room)).collect()
}

fn tarjeta<'a>(app: &'a App, forma: Forma<'a>) -> Element<'a, Message> {
    let (hora, advance, lang) = (app.hora, app.ui_advance, app.lang);
    let alto = forma.alto();
    let Forma {
        card,
        listas,
        abierta,
        caben,
        avisos,
        agentes,
    } = forma;
    let mut rotulo = format!("{KANJI} · {}", t(lang, "plan"));
    if let Some(n) = &card.number {
        rotulo.push(' ');
        rotulo.push_str(n);
    }
    let cuenta = format!("{}/{}", self::hechas(card), card.total);
    let mut c: Column<'a, Message> = column![
        cabeza(rotulo, &card.id, app.reducir),
        titulo(&card.name, cuenta, ROOM, advance),
        sub(&card.branch, card.started, ROOM, hora, advance, lang),
        avance(card),
    ];
    if let Some(tarea) = &card.current {
        c = c.push(actual(card, tarea, hora, advance, lang, app.reducir));
    }
    if !avisos.is_empty() {
        let lineas = avisos
            .into_iter()
            .map(|s| linea(s, UI_FONT, VALOR, AVISO_H, look::ambar(), 1.0));
        c = c.push(container(column(lineas)).padding(Padding::from([0.0, MARGEN]).top(AVISO_TOP)));
    }
    if let Some(agentes) = agentes {
        c = c.push(los_agentes(app, card, agentes));
    }
    if let Some(f) = listas.faltan {
        c = c.push(las_que_faltan(card, f, abierta, advance, lang, app.reducir));
    }
    let completa = listas.hechas.is_some();
    if let Some(h) = listas.hechas {
        c = c.push(las_hechas(card, h, advance, lang));
    }
    if caben {
        c = c.push(pie(card, completa, lang, app.reducir));
    }
    let dentro = Size::new(ADENTRO, alto - 2.0);
    placa(Size::new(W, alto), fondo(dentro, completa), c)
}

/// El samurái y, con la tarjeta completa, el kanji.
fn fondo<'a>(dentro: Size, completa: bool) -> Element<'a, Message> {
    let (iw, ih) = ARTE.tamano();
    let [h, y] = if completa {
        [ARTE_H, dentro.height + ARTE_FUERA - ARTE_H]
    } else {
        ARTE_ENCOGIDA
    };
    let w = h * iw / ih;
    let lugar = Rectangle::new(
        Point::new(dentro.width + ARTE_FUERA - w, y),
        Size::new(w, h),
    );
    stack![
        space(),
        lamina_de(enmascarado(ARTE, look::tinta()), lugar, ARTE_ALPHA),
        fantasma(completa.then_some(KANJI), BK, 1.0),
    ]
    .width(dentro.width)
    .height(dentro.height)
    .clip(true)
    .into()
}

/// El rótulo («計 · PLAN 7»), con «–» para esconder la tarjeta o el tablero `id` y «×» para cerrarlos: cada uno en su
/// caja de `CAJA` (`tocable::ctl`), con su signo en la letra del estado y su halo. Mide `CAJA_FUERA` más que `CABEZA`,
/// lo que cuelga la caja; `titulo` se lo quita a lo de arriba del nombre.
pub(crate) fn cabeza<'a>(texto: String, id: &str, reducir: bool) -> Element<'a, Message> {
    let ctl = |signo: &str, vista| {
        let signo = con_halo_heredado(signo.to_owned(), UI_FONT, CTL, CTL, look::alzado(), 2);
        Element::new(
            Tocable::new(container(signo).center(CAJA), tocable::ctl())
                .width(CAJA)
                .height(CAJA)
                .on_press(Some(Message::VistaDePlan(id.to_owned(), vista)))
                .reducir(reducir),
        )
    };
    row![
        container(rotulo(texto, 1.0))
            .width(Fill)
            .align_bottom(CABEZA)
            .clip(true),
        container(row![ctl("–", Vista::Pastilla), ctl("×", Vista::Cerrada)].spacing(CAJA_GAP))
            .padding(Padding::ZERO.top(CABEZA - CTL - CAJA_FUERA)),
    ]
    .spacing(CAJA_GAP)
    .height(CABEZA + CAJA_FUERA)
    .padding(Padding::ZERO.left(MARGEN).right(MARGEN - CAJA_FUERA))
    .into()
}

/// Un botón sin caja y de ancho completo, que responde como un renglón: encima, la tinta al 6 %; presionado, al 16 %, y
/// se encoge a `ENCOGE_RENGLON`. Lo de adentro trae su color, el de los rótulos (`apagado`).
fn boton<'a>(
    dentro: impl Into<Element<'a, Message>>,
    clic: Message,
    reducir: bool,
) -> Element<'a, Message> {
    let estilo = tocable::renglon(look::apagado(), look::tinta());
    let boton = Tocable::new(dentro, estilo)
        .width(Fill)
        .on_press(Some(clic))
        .reducir(reducir);
    Element::new(boton)
}

/// La fila de la tarea actual con su agente: su `fondo` y su `borde` de hoy en reposo, y, encima y presionada, como un
/// renglón, con la tinta al 6 y al 16 % sobre su fondo, y encogida a `ENCOGE_RENGLON`. Es la única fila sobre la
/// terminal.
fn sobre_la_terminal(fondo: Color, borde: Color) -> Estilo {
    let renglon = tocable::renglon(look::tinta(), look::tinta());
    let sobre_el_fondo = |a: Aspecto| Aspecto {
        fondo: look::sobre(a.fondo, a.fondo.a, fondo),
        borde,
        ..a
    };
    Estilo {
        reposo: sobre_el_fondo(renglon.reposo),
        encima: sobre_el_fondo(renglon.encima),
        presionado: sobre_el_fondo(renglon.presionado),
    }
}

/// El nombre y cuántas van, en `room` px: si no caben, se corta el nombre. Va bajo `cabeza`, que ya ocupa `CAJA_FUERA`
/// de lo de arriba.
pub(crate) fn titulo<'a>(
    nombre: &str,
    cuenta: String,
    room: f32,
    advance: f32,
) -> Element<'a, Message> {
    let w = text_width(cells(&cuenta), advance * CUENTA / UI_SIZE);
    let nombre = cortado(nombre, NOMBRE, room - NOMBRE_GAP - w);
    row![
        linea(nombre, DISPLAY_FONT, NOMBRE, NOMBRE_H, look::tinta(), 1.0),
        space::horizontal(),
        con_halo_fuerte(
            cuenta,
            UI_FONT,
            CUENTA,
            CUENTA + 4.0,
            look::suave(),
            look::alzado()
        ),
    ]
    .align_y(iced::Alignment::End)
    .height(NOMBRE_TOP - CAJA_FUERA + NOMBRE_H)
    .padding(Padding::from([0.0, MARGEN]).top(NOMBRE_TOP - CAJA_FUERA))
    .into()
}

/// Lo que va bajo el nombre, `que` (la rama de un plan) y cuándo empezó, en `room` px: si no caben, se corta `que`.
pub(crate) fn sub<'a>(
    que: &str,
    started: Option<u64>,
    room: f32,
    hora: SystemTime,
    advance: f32,
    lang: &str,
) -> Element<'a, Message> {
    let advance = advance * SUB / UI_SIZE;
    let empezo =
        started.map(|s| hace_en("empezo-hace", "empezo-ahora", &desde(s, hora, lang), lang));
    let partes = match (que, empezo) {
        ("", empezo) => empezo.unwrap_or_default(),
        (que, None) => cortar(que, advance, room),
        (que, Some(empezo)) => {
            let fin = format!(" · {empezo}");
            let libre = room - text_width(cells(&fin), advance);
            format!("{}{fin}", cortar(que, advance, libre))
        }
    };
    container(con_halo_fuerte(
        partes,
        UI_FONT,
        SUB,
        SUB,
        look::apagado(),
        look::alzado(),
    ))
    .height(SUB_TOP + SUB)
    .padding(Padding::from([0.0, MARGEN]).top(SUB_TOP))
    .into()
}

/// La raya con lo hecho y su nodo, en óxido o, si terminó, en verde.
fn avance<'a>(card: &PlanCard) -> Element<'a, Message> {
    let parte = (hechas(card) as f32 / card.total.max(1) as f32).min(1.0);
    let color = if listo(card) {
        look::verde()
    } else {
        look::oxido()
    };
    container(raya_con_nodo(ROOM, parte, look::linea_fuerte(), color))
        .padding(
            Padding::from([0.0, MARGEN])
                .top(RAYA_TOP)
                .bottom(RAYA_BOTTOM),
        )
        .into()
}

/// Una raya de `w` px con su `parte` marcada en `tramo` y, al final de esta, el nodo en `nodo`.
pub(crate) fn raya_con_nodo<'a>(
    w: f32,
    parte: f32,
    tramo: Color,
    nodo: Color,
) -> Element<'a, Message> {
    let x = w * parte;
    let en = |x: f32, alto: f32, e| pin(e).position(Point::new(x, (RAYA_H - alto) / 2.0));
    stack![
        en(0.0, 1.0, raya(w, 1.0, look::linea_suave())),
        en(0.0, TRAMO, raya(x, TRAMO, tramo)),
        en(
            (x - NODO / 2.0).clamp(0.0, w - NODO),
            NODO,
            punto(NODO, nodo)
        ),
    ]
    .width(w)
    .height(RAYA_H)
    .into()
}

/// El contorno de un punto, sin relleno: el agente quieto (`.quieto > .pt`).
pub(crate) fn anillo<'a>(lado: f32, color: Color) -> Element<'a, Message> {
    container(space())
        .width(lado)
        .height(lado)
        .style(move |_| {
            let borde = iced::border::rounded(lado / 2.0).width(ANILLO);
            container::Style::default().border(borde.color(color))
        })
        .into()
}

pub(crate) fn punto<'a>(lado: f32, color: Color) -> Element<'a, Message> {
    container(space())
        .width(lado)
        .height(lado)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: iced::border::rounded(lado / 2.0),
            ..container::Style::default()
        })
        .into()
}

/// La tarea que corre, sobre el negro de la terminal como la pestaña activa; si espera a la persona, en ámbar. Con su
/// agente, un clic lleva a él y responde con tiempo (`sobre_la_terminal`); sin él, queda quieta en su caja (H5).
fn actual<'a>(
    card: &PlanCard,
    tarea: &PlanTask,
    hora: SystemTime,
    advance: f32,
    lang: &str,
    reducir: bool,
) -> Element<'a, Message> {
    let espera = card.stuck.is_some();
    let va = || {
        tarea
            .started
            .map_or_else(String::new, |s| desde(s, hora, lang))
    };
    let valor = match &card.stuck {
        Some(Stuck::Waiting { kind, .. }) => que_espera(*kind, lang).to_owned(),
        _ => va(),
    };
    let (fondo, borde, tono, color) = if espera {
        let ambar = look::ambar();
        (look::fondo_espera(), look::borde_espera(), ambar, ambar)
    } else {
        let negro = look::terminal(1.0);
        (negro, negro, look::oxido(), look::apagado())
    };
    let w = text_width(cells(&valor), advance * VALOR / UI_SIZE);
    let room = ADENTRO - 2.0 * (ACTUAL_X + ACTUAL_PAD) - MARCA_W - 2.0 * GAP - 2.0 * PUNTO - w;
    let titulo = cortar(&tarea.title, advance * TITULO / UI_SIZE, room);
    // Sin halo: no cae sobre el grabado.
    let texto = |s: String, size, color| {
        text(s)
            .font(UI_FONT)
            .size(size)
            .line_height(LineHeight::Absolute(TITULO_H.into()))
            .wrapping(Wrapping::None)
            .color(color)
    };
    let dentro = row![
        container(texto("//".into(), TITULO, look::tenue())).width(MARCA_W),
        row![punto(PUNTO, tono), texto(titulo, TITULO, look::tinta())]
            .spacing(PUNTO)
            .align_y(Center)
            .width(Fill),
        texto(valor, VALOR, color),
    ]
    .spacing(GAP)
    .align_y(Center)
    .height(Fill);
    let dentro = container(dentro).padding([0.0, ACTUAL_PAD]);
    let fila: Element<'a, Message> = match &card.agent {
        Some(agente) => {
            let fila = Tocable::new(dentro, sobre_la_terminal(fondo, borde))
                .width(Fill)
                .height(ACTUAL_H)
                .radio(ACTUAL_RADIO)
                .on_press(Some(Message::IrAlAgente(agente.clone())))
                .reducir(reducir);
            Element::new(fila)
        }
        None => dentro
            .width(Fill)
            .height(ACTUAL_H)
            .style(move |_| container::Style {
                background: Some(Background::Color(fondo)),
                border: iced::border::rounded(ACTUAL_RADIO).width(1.0).color(borde),
                ..container::Style::default()
            })
            .into(),
    };
    container(fila).padding([0.0, ACTUAL_X]).into()
}

/// El título de una lista, su raya y cuántas son, con `marca` antes.
fn titulo_de_lista<'a>(
    clave: &'static str,
    cuenta: String,
    marca: Option<Element<'a, Message>>,
    lang: &str,
) -> Row<'a, Message> {
    row![
        rotulo(t(lang, clave).to_owned(), 1.0),
        raya(Fill, 1.0, look::linea_suave()),
    ]
    .push(marca)
    .push(con_halo_fuerte(
        cuenta,
        UI_FONT,
        ROTULO,
        ROTULO,
        look::apagado(),
        look::alzado(),
    ))
    .spacing(SEC_GAP)
    .align_y(Center)
    .height(TITULO_DE_LISTA)
    .padding(Padding::ZERO.top(SEC_TOP).bottom(SEC_BOTTOM))
}

/// «AGENTES», cuántos y, si alguno está quieto, cuántos, con el anillo; abierta, el bloque de sus agentes y su hilo, y
/// la flecha hacia arriba. Mientras se abre o se cierra, se ve lo que mide y la flecha gira. Un clic en el título la
/// abre o la cierra.
fn los_agentes<'a>(app: &'a App, card: &'a PlanCard, agentes: Agentes) -> Element<'a, Message> {
    let lang = app.lang;
    let ahora = app
        .hora
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut cuenta = card.agents.len().to_string();
    let marca = match quietos(&card.agents, ahora) {
        0 => None,
        n => {
            let cuantos = match n {
                1 => t(lang, "un-quieto").to_owned(),
                n => t(lang, "n-quietos").replace("{n}", &n.to_string()),
            };
            cuenta = format!("{cuenta} · {cuantos}");
            Some(anillo(NODO, look::ambar()))
        }
    };
    // Media vuelta: de abajo, cerrada, a arriba, abierta.
    let flecha = girado(
        "caret-down",
        CHECK_ICONO,
        look::apagado(),
        agentes.t * std::f32::consts::PI,
    );
    let titulo = titulo_de_lista("agentes-rotulo", cuenta, marca, lang).push(flecha);
    let bloque = agentes.abierta.then(|| {
        let abierto = app.abierto(&card.id);
        let b = bloque(&card.id, &card.agents, &card.thread, &abierto, ROOM, app);
        a_medias(b, agentes.bloque, agentes.t)
    });
    let clic = Message::AgentesDePlan(card.id.clone());
    column![boton(titulo, clic, app.reducir)]
        .push(bloque)
        .padding([0.0, MARGEN])
        .into()
}

/// «y 12 más»: las que no caben.
fn y_mas<'a>(ocultas: usize, lang: &str) -> Option<Element<'a, Message>> {
    let mas = t(lang, "y-mas").replace("{n}", &ocultas.to_string());
    (ocultas > 0).then(|| {
        container(linea(mas, UI_FONT, TITULO, TITULO_H, look::apagado(), 1.0))
            .height(FILA_H)
            .align_y(Center)
            .padding(Padding::ZERO.left(CHECK + GAP))
            .into()
    })
}

/// «FALTAN» y, si está abierta, sus renglones con su número. Un clic en el título la abre o la cierra.
fn las_que_faltan<'a>(
    card: &PlanCard,
    Renglones { vistas, ocultas }: Renglones,
    abierta: bool,
    advance: f32,
    lang: &str,
    reducir: bool,
) -> Element<'a, Message> {
    let flecha = if abierta { "caret-up" } else { "caret-down" };
    let titulo = titulo_de_lista("faltan", card.pending.len().to_string(), None, lang).push(icon(
        flecha,
        CHECK_ICONO,
        look::apagado(),
    ));
    let filas = card.pending[..vistas].iter().map(|tarea| {
        let n = linea(
            tarea.n.to_string(),
            UI_FONT,
            VALOR,
            TITULO_H,
            look::apagado(),
            1.0,
        );
        let titulo = cortar(&tarea.title, advance * TITULO / UI_SIZE, ROOM - CHECK - GAP);
        row![
            container(n).center_x(CHECK),
            linea(titulo, UI_FONT, TITULO, TITULO_H, look::suave(), 1.0),
        ]
        .spacing(GAP)
        .align_y(Center)
        .height(FILA_H)
        .into()
    });
    let clic = Message::FaltanDePlan(card.id.clone());
    column![boton(titulo, clic, reducir)]
        .extend(filas)
        .extend(y_mas(ocultas, lang))
        .padding([0.0, MARGEN])
        .into()
}

/// «HECHAS», cuántas, y sus renglones.
fn las_hechas<'a>(
    card: &PlanCard,
    Renglones { vistas, ocultas }: Renglones,
    advance: f32,
    lang: &str,
) -> Element<'a, Message> {
    let vistas = &card.finished[card.finished.len() - vistas..];
    column![titulo_de_lista(
        "hechas",
        hechas(card).to_string(),
        None,
        lang
    )]
    .extend(y_mas(ocultas, lang))
    .extend(vistas.iter().map(|h| hecha(h, advance)))
    .padding([0.0, MARGEN])
    .into()
}

/// Una hecha con lo que tardó, o una que hay que arreglar, con su ✕.
fn hecha<'a>(h: &PlanDone, advance: f32) -> Element<'a, Message> {
    let tardo = h
        .secs
        .map_or_else(String::new, |s| format!("{}m", (s / 60).max(1)));
    let w = text_width(cells(&tardo), advance * VALOR / UI_SIZE);
    let room = ROOM - CHECK - 3.0 * GAP - LINEA_MIN - w;
    let titulo = cortar(&h.title, advance * TITULO / UI_SIZE, room);
    let marca = if h.failed {
        icon("x", CHECK_ICONO, look::peligro())
    } else {
        icon("check", CHECK_ICONO, look::verde())
    };
    row![
        container(marca).center_x(CHECK),
        linea(titulo, UI_FONT, TITULO, TITULO_H, look::suave(), 1.0),
        raya(Fill, 1.0, look::linea_suave()),
        con_halo_fuerte(
            tardo,
            UI_FONT,
            VALOR,
            TITULO_H,
            look::suave(),
            look::alzado()
        ),
    ]
    .spacing(GAP)
    .align_y(Center)
    .height(FILA_H)
    .into()
}

/// «Solo la tarea actual» o, encogida, «Ver las 7 hechas».
fn pie<'a>(card: &PlanCard, completa: bool, lang: &str, reducir: bool) -> Element<'a, Message> {
    let (texto, otra) = if completa {
        (format!("↑ {}", t(lang, "solo-la-actual")), Vista::Encogida)
    } else {
        let ver = t(lang, "ver-las-hechas").replace("{n}", &hechas(card).to_string());
        (format!("↓ {ver}"), Vista::Completa)
    };
    let dentro = container(rotulo(texto, 1.0))
        .width(Fill)
        .padding(Padding::from([0.0, MARGEN]).top(PIE_TOP).bottom(PIE_BOTTOM));
    boton(dentro, Message::VistaDePlan(card.id.clone(), otra), reducir)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, SystemTime};

    use iced::advanced::widget::Tree;
    use iced::{Color, Point, Rectangle, Size, Theme, mouse};
    use tsuba_plugin::{
        AgentKind, BlockedKind, FromPlugin, PlanDone, PlanTask, Stuck, ThreadMsg, Way,
    };

    use super::*;
    use crate::bindings::Action;
    use crate::grid::PaneId;
    use crate::header::tests::{is, px, render, render_a};
    use crate::look::tests::poner;
    use crate::look::{self, ALZADO, LENTO, NEGRO, RUST, sobre};
    use crate::palette::PALETTE;
    use crate::palette::tests::Ui;
    use crate::panel_proyecto::tests::{donde, entintado, hay, textos};
    use crate::sheet_spec::tests::{click_in, widgets_click};
    use crate::tab_life::tests::with_tabs;
    use crate::taisho_vista::tests::trabaja;
    use crate::tema::contraste;
    use crate::tema::tests::los_14;

    /// El reloj de las pruebas.
    pub(crate) const AHORA: u64 = 1_797_001_200;

    /// El plan 7 del boceto: 7 hechas, la 8 desde hace 3 minutos y el plan desde hace 2 horas.
    pub(crate) fn plan_7() -> PlanCard {
        let hechas = [
            ("El protocolo crece", 10),
            ("El plugin tsuba-github", 8),
            ("El cliente HTTP", 10),
            ("La sesión y el llavero", 70),
            ("PR e issues, en vivo", 43),
            ("Las acciones", 29),
            ("La capa partida", 47),
        ];
        PlanCard {
            id: "raccoon:7/GitHub, nativo".into(),
            number: Some("7".into()),
            name: "GitHub, nativo".into(),
            branch: "plan-7-github".into(),
            started: Some(AHORA - 2 * 3600),
            updated: AHORA - 3 * 60,
            total: 11,
            current: Some(PlanTask {
                n: 8,
                title: "La ventana de ajustes".into(),
                started: Some(AHORA - 3 * 60),
            }),
            finished: hechas
                .map(|(title, min)| PlanDone {
                    title: title.into(),
                    secs: Some(min * 60),
                    failed: false,
                })
                .to_vec(),
            pending: [(9, "El cajón"), (10, "Los textos"), (11, "El cierre")]
                .map(|(n, title)| PlanTask {
                    n,
                    title: title.into(),
                    started: None,
                })
                .to_vec(),
            agent: None,
            working: true,
            stuck: None,
            ..Default::default()
        }
    }

    pub(crate) fn espera(kind: BlockedKind, min: u64) -> Option<Stuck> {
        Some(Stuck::Waiting {
            kind,
            since: AHORA - min * 60,
        })
    }

    /// Una app de `n` pestañas (100, 101…), en español, en una ventana de `size`, a la hora `AHORA`.
    pub(crate) fn mesa(n: usize, size: Size) -> App {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let mut app = with_tabs(&["a", "b", "c"][..n], 0);
        app.lang = "es";
        app.hora = SystemTime::UNIX_EPOCH + Duration::from_secs(AHORA);
        let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        app
    }

    /// `card` para el panel `pane`, como la manda el plugin.
    pub(crate) fn llega(app: &mut App, pane: PaneId, card: Option<PlanCard>) {
        let pane = app.pane_ref(pane);
        let card = card.map(Box::new);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::PlanCard { pane, card },
        ));
    }

    /// La del boceto en su ventana.
    pub(crate) const VENTANA: Size = Size::new(1200.0, 560.0);

    fn con(card: PlanCard) -> App {
        let mut app = mesa(1, VENTANA);
        llega(&mut app, 100, Some(card));
        app
    }

    /// Los textos de la tarjeta, de arriba abajo y sin los repetidos del halo.
    fn dice(app: &App) -> Vec<String> {
        let mut t: Vec<_> = textos(app)
            .into_iter()
            .filter(|(_, r)| r.x > app.window.width - 22.0 - 320.0 && r.y > 54.0)
            .filter(|(_, r)| r.y < app.window.height - crate::chrome::FOOT)
            .collect();
        t.sort_by(|(_, a), (_, b)| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());
        t.into_iter().map(|(s, _)| s).collect()
    }

    fn medio(r: Rectangle) -> Point {
        Point::new(r.center_x(), r.center_y())
    }

    /// Un clic en el texto `en`, y lo que se mueve, ya en su lugar.
    fn clic(app: &mut App, en: &str) {
        let p = medio(donde(&textos(app), en));
        let size = app.window;
        click_in(app, p, size);
        crate::agentes_vista::tests::asentar(app);
    }

    fn cerca(p: [u8; 3], c: Color) -> bool {
        let [r, g, b, _] = c.into_rgba8();
        p.iter().zip([r, g, b]).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn the_card_sits_top_right() {
        for size in [VENTANA, Size::new(1600.0, 900.0)] {
            let mut app = mesa(1, size);
            llega(&mut app, 100, Some(plan_7()));
            let pixels = render(app.view(), size);
            // 320 px, a 22 de la derecha y 54 de arriba.
            let (izq, der) = (size.width - 342.0, size.width - 22.0);
            let at = |x: f32, y: f32| px(&pixels, size.width, x, y);
            for (x, dentro) in [
                (izq - 2.0, false),
                (izq + 3.0, true),
                (der - 3.0, true),
                (der + 2.0, false),
            ] {
                assert_eq!(cerca(at(x, 60.0), ALZADO), dentro, "x = {x}");
            }
            assert!(!cerca(at(izq + 5.0, 52.0), ALZADO));
            assert!(cerca(at(izq + 5.0, 57.0), ALZADO));
        }
        // Un cuadro antes de que la app sepa del tamaño nuevo, ya va en la orilla nueva.
        let app = con(plan_7());
        let pixels = render(app.view(), Size::new(1300.0, 560.0));
        assert!(cerca(px(&pixels, 1300.0, 1300.0 - 25.0, 60.0), ALZADO));
    }

    /// Con el explorador abierto va sobre la terminal, con el mismo margen, y no tapa la página.
    #[cfg(target_os = "macos")]
    #[test]
    fn with_a_page_it_sits_on_the_terminal() {
        let mut app = mesa(1, VENTANA);
        app.en_os(crate::bindings::Os::Mac);
        llega(&mut app, 100, Some(plan_7()));
        let sola = app.tarjeta_rect().unwrap();
        let _ = app.action(Action::Pagina);
        let terminal = app.panel_de_la_terminal();
        assert!(app.lado_de_la_pagina() > 0.0);
        let r = app.tarjeta_rect().unwrap();
        let margen = |r: Rect, orilla: f32| orilla - (r.x + r.w);
        let antes = margen(sola, VENTANA.width - crate::chrome::PANEL_GAP);
        assert_eq!(margen(r, terminal.x + terminal.w), antes);
        assert_eq!((r.y, r.w, r.h), (sola.y, sola.w, sola.h));
        // Se dibuja donde dice.
        let nombre = donde(&textos(&app), "GitHub, nativo");
        assert!(nombre.x > r.x && nombre.x < r.x + 40.0, "{nombre:?}");
        // Si en la terminal no cabe, es la pastilla.
        let size = Size::new(700.0, VENTANA.height);
        let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
        assert!(app.lado_de_la_pagina() > 0.0);
        assert!(app.plan_view().is_none() && app.plan_en_la_barra().is_some());
    }

    #[test]
    fn it_reads_like_the_mock() {
        let mut esperado = vec![
            "計 · PLAN 7",
            "–",
            "×",
            "GitHub, nativo",
            "7/11",
            "plan-7-github · empezó hace 2 h",
            "//",
            "La ventana de ajustes",
            "3 min",
            "FALTAN",
            "3",
            "HECHAS",
            "7",
        ];
        let hechas = [
            ("El protocolo crece", "10m"),
            ("El plugin tsuba-github", "8m"),
            ("El cliente HTTP", "10m"),
            ("La sesión y el llavero", "70m"),
            ("PR e issues, en vivo", "43m"),
            ("Las acciones", "29m"),
            ("La capa partida", "47m"),
        ];
        esperado.extend(hechas.iter().flat_map(|(t, v)| [*t, *v]));
        esperado.push("↑ SOLO LA TAREA ACTUAL");
        let t = textos(&con(plan_7()));
        let filas = hechas.map(|(titulo, _)| donde(&t, titulo).y);
        assert!(filas.is_sorted(), "en el orden del plan: {filas:?}");
        let mut dicho = dice(&con(plan_7()));
        // Los de un renglón miden distinto: se comparan sin su orden fino.
        dicho.sort();
        esperado.sort();
        assert_eq!(dicho, esperado);
        // Sin número en su archivo, el rótulo no lo dice; y sin horas, tampoco.
        let mut sin = plan_7();
        (sin.number, sin.started) = (None, None);
        sin.current.as_mut().unwrap().started = None;
        sin.finished[0].secs = None;
        let t = dice(&con(sin));
        assert!(t.contains(&"計 · PLAN".to_owned()), "{t:?}");
        assert!(t.contains(&"plan-7-github".to_owned()), "{t:?}");
        assert!(!t.contains(&"3 min".to_owned()), "{t:?}");
    }

    #[test]
    fn hide_and_close_have_a_box() {
        let app = con(plan_7());
        let r = app.tarjeta_rect().unwrap();
        let pixels = render(app.view(), VENTANA);
        let at = |x: f32, y: f32| px(&pixels, VENTANA.width, x, y);
        // Las dos cajas de 24 px, separadas `CAJA_GAP`, centradas en el renglón del rótulo y `CAJA_FUERA` más allá del
        // margen: sus orillas, con borde; entre las dos, la placa.
        let derecha = r.x + 1.0 + ADENTRO - (MARGEN - CAJA_FUERA);
        let y = r.y + 1.0 + CABEZA - CTL / 2.0;
        let alzado = look::alzado();
        let borde = look::sobre(look::borde(), look::borde().a, alzado);
        let izquierda = derecha - 2.0 * CAJA - CAJA_GAP;
        for x in [
            derecha - 1.0,
            derecha - CAJA,
            izquierda + CAJA - 1.0,
            izquierda,
        ] {
            assert!(is(at(x, y), borde), "{x}: {:?}", at(x, y));
        }
        assert!(is(at(derecha - CAJA - CAJA_GAP / 2.0, y), alzado));
        assert!(is(at(derecha - 3.0, y), alzado));
        // El nombre empieza donde antes, bajo la caja: ella cuelga sobre lo de arriba de él.
        let nombre = donde(&textos(&app), "GitHub, nativo");
        assert_eq!(nombre.y, r.y + 1.0 + CABEZA + NOMBRE_TOP, "{nombre:?}");
        assert!(y + CAJA / 2.0 <= nombre.y, "{nombre:?}");
    }

    #[test]
    fn the_current_task_is_on_the_terminal_black() {
        let app = con(plan_7());
        let t = textos(&app);
        let pixels = render(app.view(), VENTANA);
        let at = |x: f32, y: f32| px(&pixels, VENTANA.width, x, y);
        let r = donde(&t, "La ventana de ajustes");
        let y = r.center_y();
        // Detrás del texto, el negro; arriba y a los lados, la hoja.
        assert!(cerca(at(r.x - 3.0, y - 12.0), NEGRO));
        assert!(cerca(at(VENTANA.width - 22.0 - 3.0, y), ALZADO));
        // Su punto, en óxido, antes del texto.
        assert!((1..14).any(|dx| cerca(at(r.x - dx as f32, y), RUST)));
        assert!(entintado(&pixels, VENTANA.width, r));
    }

    #[test]
    fn a_fixing_task_has_its_cross() {
        let verde_o_rojo = |failed: bool| {
            let mut card = plan_7();
            card.finished[6].failed = failed;
            let app = con(card);
            let r = donde(&textos(&app), "La capa partida");
            let pixels = render(app.view(), VENTANA);
            let mut vistos = [0, 0];
            for x in 0..14 {
                for y in 0..14 {
                    let x = r.x - 22.0 + x as f32;
                    let p = px(&pixels, VENTANA.width, x, r.center_y() - 7.0 + y as f32);
                    // Los trazos son de menos de 1 px: cuenta el matiz.
                    vistos[0] += usize::from(p[1] > 60 && p[1] > p[0]);
                    vistos[1] += usize::from(p[0] > 60 && p[0] > 2 * p[1]);
                }
            }
            (vistos, dice(&app))
        };
        let ([verde, rojo], t) = verde_o_rojo(false);
        assert!(verde > 0 && rojo == 0, "{verde} y {rojo}");
        assert!(t.contains(&"7/11".to_owned()));
        // La que se arregla no cuenta entre las hechas.
        let ([verde, rojo], t) = verde_o_rojo(true);
        assert!(verde == 0 && rojo > 0, "{verde} y {rojo}");
        assert!(
            t.contains(&"6/11".to_owned()) && t.contains(&"6".to_owned()),
            "{t:?}"
        );
    }

    #[test]
    fn what_does_not_fit_is_counted() {
        let mut card = plan_7();
        card.total = 64;
        card.finished = (1..=60)
            .map(|n| PlanDone {
                title: format!("tarea {n}"),
                secs: None,
                failed: false,
            })
            .collect();
        let app = con(card);
        let t = textos(&app);
        // Las últimas, y arriba de ellas cuántas no se ven.
        let vistas = (1..=60).filter(|n| hay(&t, &format!("tarea {n}"))).count();
        assert!((4..20).contains(&vistas), "{vistas}");
        assert!(hay(&t, "tarea 60") && !hay(&t, "tarea 1"));
        let mas = donde(&t, &format!("y {} más", 60 - vistas));
        assert!(mas.y < donde(&t, &format!("tarea {}", 61 - vistas)).y);
        // Y no pisa la barra de abajo.
        let pie = donde(&t, "↑ SOLO LA TAREA ACTUAL");
        assert!(pie.y + pie.height < VENTANA.height - crate::chrome::FOOT);
    }

    /// `n` tareas que faltan, desde la `de`.
    fn faltan(de: u32, n: u32) -> Vec<PlanTask> {
        (de..de + n)
            .map(|n| PlanTask {
                n,
                title: format!("falta {n}"),
                started: None,
            })
            .collect()
    }

    #[test]
    fn what_is_left_opens_with_a_click() {
        let mut app = con(plan_7());
        assert!(!hay(&textos(&app), "El cajón"), "empieza cerrada");
        clic(&mut app, "FALTAN");
        let t = textos(&app);
        let y = |s: &str| donde(&t, s).y;
        // Bajo la tarea que corre y sobre las hechas, en el orden del plan y con su número.
        let orden = [
            "La ventana de ajustes",
            "FALTAN",
            "El cajón",
            "Los textos",
            "El cierre",
            "HECHAS",
        ];
        assert!(orden.map(y).is_sorted(), "{:?}", orden.map(y));
        for (n, titulo) in [("9", "El cajón"), ("10", "Los textos"), ("11", "El cierre")] {
            let (n, titulo) = (donde(&t, n), donde(&t, titulo));
            assert!(n.x < titulo.x && (n.center_y() - titulo.center_y()).abs() < 2.0);
        }
        clic(&mut app, "FALTAN");
        assert!(!hay(&textos(&app), "El cajón"));
        assert!(app.plan_view().is_some(), "la tarjeta sigue");
    }

    #[test]
    fn what_is_left_stays_open_for_its_plan() {
        let mut app = mesa(2, VENTANA);
        llega(&mut app, 100, Some(plan_7()));
        clic(&mut app, "FALTAN");
        // Avanza, se esconde y regresa: sigue abierta.
        let mut card = plan_7();
        card.pending.remove(0);
        llega(&mut app, 100, Some(card));
        assert!(!hay(&textos(&app), "El cajón") && hay(&textos(&app), "Los textos"));
        for _ in 0..2 {
            let _ = app.action(Action::Plan);
        }
        assert!(hay(&textos(&app), "Los textos"));
        // La de otro plan, no.
        let mut otro = plan_7();
        otro.id = "otro".into();
        llega(&mut app, 100, Some(otro));
        assert!(hay(&textos(&app), "FALTAN") && !hay(&textos(&app), "Los textos"));
        // Encogida no sale, y sin nada que falte tampoco.
        clic(&mut app, "↑ SOLO LA TAREA ACTUAL");
        assert!(!hay(&textos(&app), "FALTAN"));
        let mut card = plan_7();
        card.pending.clear();
        assert!(!hay(&textos(&con(card)), "FALTAN"));
    }

    #[test]
    fn what_is_left_without_done_ones() {
        let mut card = plan_7();
        card.finished.clear();
        card.pending = faltan(9, 3);
        let mut app = con(card);
        let cerrada = app.tarjeta_rect().unwrap();
        clic(&mut app, "FALTAN");
        let abierta = app.tarjeta_rect().unwrap();
        assert_eq!(abierta.h - cerrada.h, 3.0 * FILA_H);
        // El último renglón queda dentro, sin el hueco de un pie que no sale.
        let r = donde(&textos(&app), "falta 11");
        let abajo = abierta.y + abierta.h - (r.y + r.height);
        assert!((6.0..22.0).contains(&abajo), "{abajo}");
    }

    #[test]
    fn what_is_left_and_does_not_fit_is_counted() {
        for (hechas, alto) in [(7, 560.0), (0, 560.0), (7, 360.0)] {
            let mut app = mesa(1, Size::new(1200.0, alto));
            let mut card = plan_7();
            card.finished.truncate(hechas);
            card.pending = faltan(9, 40);
            card.total = hechas as u32 + 41;
            llega(&mut app, 100, Some(card));
            clic(&mut app, "FALTAN");
            let t = textos(&app);
            // Las primeras, y al final cuántas no se ven.
            let vistas = (9..49).filter(|n| hay(&t, &format!("falta {n}"))).count();
            assert!((1..20).contains(&vistas), "{hechas} {alto}: {vistas}");
            assert!(hay(&t, "falta 9"));
            let mas = donde(&t, &format!("y {} más", 40 - vistas));
            assert!(mas.y > donde(&t, &format!("falta {}", 8 + vistas)).y);
            let r = app.tarjeta_rect().unwrap();
            assert!(r.y + r.h <= alto - crate::chrome::FOOT, "no pisa la barra");
            // Abrir las que faltan no se lleva las hechas mientras haya lugar.
            assert_eq!(hay(&t, "HECHAS"), hechas > 0 && alto > 500.0);
        }
    }

    #[test]
    fn what_is_left_opens_whenever_it_shows() {
        // En una ventana baja, el título solo sale si al abrirlo cabe algún renglón.
        for alto in (240..460).step_by(5) {
            let mut app = mesa(1, Size::new(1200.0, alto as f32));
            let mut card = plan_7();
            card.pending = faltan(9, 6);
            llega(&mut app, 100, Some(card));
            if app.plan_view().is_some() && hay(&textos(&app), "FALTAN") {
                clic(&mut app, "FALTAN");
                assert!(hay(&textos(&app), "falta 9"), "{alto}");
            }
        }
    }

    #[test]
    fn the_small_card_always_has_a_way_back() {
        // Con la lista abierta no caben las hechas, pero encogida no se ve: el pie sigue.
        let mut app = mesa(1, VENTANA);
        let mut card = plan_7();
        card.pending = faltan(9, 6);
        llega(&mut app, 100, Some(card.clone()));
        clic(&mut app, "FALTAN");
        clic(&mut app, "↑ SOLO LA TAREA ACTUAL");
        for alto in [560.0, 440.0, 420.0, 400.0, 385.0] {
            let size = Size::new(1200.0, alto);
            let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
            assert!(hay(&textos(&app), "↓ VER LAS 7 HECHAS"), "{alto}");
        }
        // Sin hechas no hay nada que encoger: las que faltan salen.
        card.finished.truncate(1);
        card.finished[0].failed = true;
        llega(&mut app, 100, Some(card));
        let _ = app.update(Message::Window(iced::window::Event::Resized(VENTANA)));
        assert!(hay(&textos(&app), "FALTAN"));
    }

    #[test]
    fn only_current_shrinks_it() {
        let mut app = con(plan_7());
        clic(&mut app, "↑ SOLO LA TAREA ACTUAL");
        let t = textos(&app);
        assert!(hay(&t, "La ventana de ajustes") && !hay(&t, "Las acciones"));
        assert!(!hay(&t, "HECHAS"));
        // El samurái se ve entero, más chico: su casco llega a la raya, donde antes no había nada. Y sin el kanji.
        let tinta = |app: &App, r: Rectangle| {
            let pixels = render(app.view(), VENTANA);
            let en = |x: u32, y: u32| px(&pixels, VENTANA.width, r.x + x as f32, r.y + y as f32);
            (0..r.width as u32)
                .flat_map(|x| (0..r.height as u32).map(move |y| (x, y)))
                .filter(|&(x, y)| !cerca(en(x, y), ALZADO))
                .count()
        };
        let orilla = VENTANA.width - 22.0;
        let casco = Rectangle::new(Point::new(orilla - 70.0, 130.0), Size::new(60.0, 12.0));
        let kanji = Rectangle::new(Point::new(orilla - 285.0, 154.0), Size::new(40.0, 8.0));
        let abierta = con(plan_7());
        assert!(tinta(&app, casco) > 60 && tinta(&abierta, casco) == 0);
        assert!(tinta(&app, kanji) == 0 && tinta(&abierta, kanji) > 30);
        clic(&mut app, "↓ VER LAS 7 HECHAS");
        assert!(hay(&textos(&app), "Las acciones"));
        // Sin hechas no hay qué esconder.
        let mut nuevo = plan_7();
        nuevo.finished.clear();
        let t = dice(&con(nuevo));
        assert!(
            !t.iter().any(|s| s.starts_with('↑') || s.starts_with('↓')),
            "{t:?}"
        );
        assert!(t.contains(&"0/11".to_owned()));
        // La única que había se está arreglando: tampoco hay hechas.
        let mut una = plan_7();
        una.finished.truncate(1);
        una.finished[0].failed = true;
        let t = dice(&con(una));
        assert!(
            !t.iter().any(|s| s.starts_with('↑')) && !t.contains(&"HECHAS".to_owned()),
            "{t:?}"
        );
    }

    #[test]
    fn a_waiting_agent_turns_it_amber() {
        for (kind, dice_que) in [
            (BlockedKind::Permission, "permiso"),
            (BlockedKind::Question, "respuesta"),
            (BlockedKind::None, "respuesta"),
            (BlockedKind::Auth, "sesión"),
        ] {
            let mut card = plan_7();
            card.stuck = espera(kind, 6);
            let app = con(card);
            let t = textos(&app);
            assert!(hay(&t, dice_que) && hay(&t, "desde hace 6 min"), "{kind:?}");
            assert!(!hay(&t, "3 min"));
            let r = donde(&t, "La ventana de ajustes");
            let pixels = render(app.view(), VENTANA);
            let p = px(&pixels, VENTANA.width, r.x - 3.0, r.center_y() - 12.0);
            assert!(cerca(p, look::fondo_espera()), "{p:?}");
        }
        // Recién llegado.
        let mut card = plan_7();
        card.stuck = espera(BlockedKind::Permission, 0);
        assert!(hay(&textos(&con(card)), "desde ahora"));
    }

    #[test]
    fn between_tasks_the_line_says_what_it_waits_for() {
        for (kind, min, linea) in [
            (BlockedKind::Permission, 6, "permiso · desde hace 6 min"),
            (BlockedKind::Question, 0, "respuesta · desde ahora"),
        ] {
            let mut card = plan_7();
            (card.current, card.stuck) = (None, espera(kind, min));
            let t = textos(&con(card));
            assert!(hay(&t, linea), "{t:?}");
        }
    }

    #[test]
    fn what_came_back_waiting_does_not_invent_since_when() {
        // `tsuba-sesion` no guarda desde cuándo, y el plugin cuenta desde que volvió la app: el pie calla esa hora.
        let info = tsuba_sesion::PaneInfo {
            pane: 100,
            title: None,
            pwd: None,
            program: Some("claude".into()),
            cwd: None,
            command: None,
            exited: None,
            news: false,
            status: vec![tsuba_term::Event::ProgramStatus {
                id: String::new(),
                app: "claude-code".into(),
                state: RunState::Blocked,
                kind: BlockedKind::Permission,
                progress: None,
                title: String::new(),
                message: String::new(),
            }],
        };
        let mira = |kind, corre: bool| {
            let mut app = mesa(1, VENTANA);
            app.al_volver
                .insert(100, crate::salir::AlVolver::de(&info, 2400).unwrap());
            let mut card = plan_7();
            card.agent = Some(app.pane_ref(100));
            card.stuck = espera(kind, 2);
            card.current = card.current.filter(|_| corre);
            llega(&mut app, 100, Some(card));
            dice(&app)
        };
        let t = mira(BlockedKind::Permission, true);
        assert!(t.contains(&"permiso".to_owned()), "{t:?}");
        assert!(!t.iter().any(|s| s.starts_with("desde")), "{t:?}");
        let t = mira(BlockedKind::Permission, false);
        assert!(t.contains(&"permiso".to_owned()), "{t:?}");
        // Si ya espera otra cosa, esa hora sí se sabe.
        let t = mira(BlockedKind::Question, true);
        assert!(t.contains(&"desde hace 2 min".to_owned()), "{t:?}");
    }

    #[test]
    fn a_blocked_task_says_its_note() {
        let mut card = plan_7();
        card.stuck = Some(Stuck::Note {
            text: "¿A o B?".into(),
        });
        let t = textos(&con(card.clone()));
        assert!(hay(&t, "¿A o B?") && hay(&t, "3 min"));
        // Una larga va en dos renglones, partida entre palabras, y lo que sobra se corta.
        let larga = "lista para que Javier la vea en la Mac y dé el OK para fusionar";
        card.stuck = Some(Stuck::Note { text: larga.into() });
        let t = dice(&con(card.clone()));
        let dos: Vec<_> = t.iter().filter(|s| larga.contains(s.as_str())).collect();
        assert_eq!(dos.len(), 2, "{t:?}");
        assert_eq!(format!("{} {}", dos[0], dos[1]), larga);
        card.stuck = Some(Stuck::Note {
            text: "palabra ".repeat(25),
        });
        let t = dice(&con(card));
        let notas: Vec<_> = t.iter().filter(|s| s.starts_with("palabra")).collect();
        assert_eq!(notas.len(), 2);
        assert!(notas[1].ends_with('…'));
    }

    #[test]
    fn half_an_hour_without_progress_is_said() {
        let linea = |min: u64, working: bool, stuck: Option<Stuck>| {
            let mut card = plan_7();
            (card.updated, card.working, card.stuck) = (AHORA - min * 60, working, stuck);
            let t = dice(&con(card));
            t.into_iter().find(|s| s.starts_with("sin avance"))
        };
        assert_eq!(linea(29, true, None), None);
        assert_eq!(
            linea(30, true, None).as_deref(),
            Some("sin avance hace 30 min")
        );
        assert_eq!(
            linea(130, true, None).as_deref(),
            Some("sin avance hace 2 h")
        );
        // Si no trabaja, o si ya dice por qué está parado, no.
        assert_eq!(linea(40, false, None), None);
        assert_eq!(linea(40, true, espera(BlockedKind::Permission, 6)), None);
    }

    #[test]
    fn the_amber_reads_in_every_theme() {
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            for (que, color, fondo) in [
                ("la tarea", look::tinta(), look::terminal(1.0)),
                ("su tiempo", look::apagado(), look::terminal(1.0)),
                ("la tarea que espera", look::tinta(), look::fondo_espera()),
                ("qué espera", look::ambar(), look::fondo_espera()),
                ("desde cuándo", look::ambar(), look::alzado()),
                ("lo que tardó", look::suave(), look::alzado()),
            ] {
                let k = contraste(color, fondo);
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
            let aprobado = sobre(look::ambar(), 0.28, look::terminal(1.0));
            assert!(nombre != "hueso" || look::fondo_espera() == aprobado);
        }
    }

    #[test]
    fn long_names_are_cut_inside_the_card() {
        let mut card = plan_7();
        let largo = "Un nombre larguísimo que no cabe de ninguna manera en la tarjeta";
        card.name = largo.into();
        card.branch = largo.replace(' ', "-");
        card.current.as_mut().unwrap().title = largo.into();
        card.finished[0].title = largo.into();
        for stuck in [None, espera(BlockedKind::Permission, 6)] {
            card.stuck = stuck;
            let app = con(card.clone());
            let t = textos(&app);
            let (izq, der) = (VENTANA.width - 342.0, VENTANA.width - 22.0);
            let mut cortados = 0;
            for (s, r) in t
                .iter()
                .filter(|(_, r)| r.x > izq && r.y > 54.0 && r.y < 500.0)
            {
                assert!(r.x + r.width <= der - 16.0 + 0.5, "«{s}» se sale: {r:?}");
                cortados += usize::from(s.contains('…'));
            }
            assert_eq!(cortados, 4);
            // La rama se corta, pero desde cuándo corre se queda.
            assert!(t.iter().any(|(s, _)| s.ends_with("… · empezó hace 2 h")));
        }
    }

    #[test]
    fn clicking_the_current_task_goes_to_the_agent() {
        let mut app = mesa(3, VENTANA);
        let mut card = plan_7();
        card.agent = Some(app.pane_ref(102));
        llega(&mut app, 100, Some(card.clone()));
        clic(&mut app, "La ventana de ajustes");
        assert_eq!(app.active, 2);
        // Uno que ya se cerró, o ninguno: no pasa nada.
        for agent in [Some("1-1".to_owned()), None] {
            let _ = app.update(Message::SelectTab(0));
            card.agent = agent;
            llega(&mut app, 100, Some(card.clone()));
            clic(&mut app, "La ventana de ajustes");
            assert_eq!(app.active, 0);
        }
    }

    #[test]
    fn the_plan_buttons_and_the_current_task_answer_with_time() {
        use std::time::Instant;

        use crate::look::{MEDIO, RAPIDO};
        use crate::tocable::{ENCOGE, ENCOGE_RENGLON, FONDO_ENCIMA, FONDO_PRESION};

        let mut app = mesa(3, VENTANA);
        let mut card = plan_7();
        card.agent = Some(app.pane_ref(102));
        llega(&mut app, 100, Some(card));
        let t = textos(&app);
        let w = app.window.width;
        let de = |[r, g, b]: [u8; 3]| Color::from_rgb8(r, g, b);
        let t0 = Instant::now();
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        let antes = ui.pixeles(&app);
        // El ratón por la interfaz, y la app asentada (`panel_vista::tests::raton`).
        let raton = |ui: &mut Ui, app: &mut App, ev| {
            ui.mouse(app, ev);
            crate::agentes_vista::tests::asentar(app);
        };
        let ms = Duration::from_millis;
        // «FALTAN» y el pie, sin caja: encima, en `MEDIO`, el fondo de tinta al 6 % sobre lo que había, arriba de su
        // letra, donde no hay nada.
        for (i, (en, arriba)) in [("FALTAN", 6.0), ("↑ SOLO LA TAREA ACTUAL", 4.0)]
            .into_iter()
            .enumerate()
        {
            let r = donde(&t, en);
            let (x, y) = (r.x + 2.0, r.y - arriba);
            let position = medio(r);
            raton(&mut ui, &mut app, mouse::Event::CursorMoved { position });
            let t1 = t0 + ms(500 * (i as u64 + 1));
            ui.cuadro(&mut app, t1);
            ui.cuadro(&mut app, t1 + MEDIO);
            let p = px(&ui.pixeles(&app), w, x, y);
            let encima = sobre(look::tinta(), FONDO_ENCIMA, de(px(&antes, w, x, y)));
            assert!(is(p, encima), "{en}: {p:?}");
        }
        // La tarea actual conserva su fondo de terminal en reposo, de orilla a orilla.
        let negro = look::terminal(1.0);
        let r = donde(&t, "La ventana de ajustes");
        let y = r.center_y();
        let izq = (w - 342.0) as usize;
        let orilla = (izq..izq + 40)
            .find(|&x| is(px(&antes, w, x as f32, y), negro))
            .expect("la fila de la actual") as f32;
        assert!(is(px(&antes, w, orilla + 3.0, y), negro));
        // Encima, en `MEDIO`, va a la tinta al 6 % sobre la terminal.
        let position = medio(r);
        raton(&mut ui, &mut app, mouse::Event::CursorMoved { position });
        let t2 = t0 + ms(2000);
        ui.cuadro(&mut app, t2);
        ui.cuadro(&mut app, t2 + MEDIO);
        let p = px(&ui.pixeles(&app), w, orilla + 3.0, y);
        assert!(is(p, sobre(look::tinta(), FONDO_ENCIMA, negro)), "{p:?}");
        // Presionada, al 16 % en `RAPIDO`, y encoge como un renglón: su orilla se corre menos de 2 px (con `ENCOGE`,
        // más de 4, y a 3 px ya no habría fila).
        let fila_w = ADENTRO - 2.0 * ACTUAL_X;
        assert!(fila_w * (1.0 - ENCOGE) / 2.0 > 4.0);
        assert!(fila_w * (1.0 - ENCOGE_RENGLON) / 2.0 < 2.0);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonPressed(mouse::Button::Left),
        );
        let t3 = t0 + ms(3000);
        ui.cuadro(&mut app, t3);
        ui.cuadro(&mut app, t3 + RAPIDO);
        let pixels = ui.pixeles(&app);
        let p = px(&pixels, w, orilla + 3.0, y);
        assert!(is(p, sobre(look::tinta(), FONDO_PRESION, negro)), "{p:?}");
        let p = px(&pixels, w, orilla, y);
        assert!(!is(p, negro), "{p:?}");
    }

    #[test]
    fn the_plan_buttons_shrink_like_rows() {
        use std::time::Instant;

        use crate::look::RAPIDO;
        use crate::tocable::{ENCOGE, ENCOGE_RENGLON, FONDO_PRESION};

        let mut app = mesa(3, VENTANA);
        llega(&mut app, 100, Some(plan_7()));
        let r = donde(&textos(&app), "FALTAN");
        let w = app.window.width;
        let t0 = Instant::now();
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        let antes = ui.pixeles(&app);
        // De ancho completo: con `ENCOGE`, su orilla se correría más de 4 px; con `ENCOGE_RENGLON`, menos de 2.
        let boton_w = ADENTRO - 2.0 * MARGEN;
        assert!(boton_w * (1.0 - ENCOGE) / 2.0 > 4.0);
        assert!(boton_w * (1.0 - ENCOGE_RENGLON) / 2.0 < 2.0);
        for ev in [
            mouse::Event::CursorMoved { position: medio(r) },
            mouse::Event::ButtonPressed(mouse::Button::Left),
        ] {
            ui.mouse(&mut app, ev);
            crate::agentes_vista::tests::asentar(&mut app);
        }
        let t1 = t0 + Duration::from_millis(500);
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + RAPIDO);
        // Presionado, el 16 % llega a 3 px de su orilla, arriba de su letra.
        let (x, y) = (r.x + 3.0, r.y - 6.0);
        let [r8, g, b] = px(&antes, w, x, y);
        let presion = sobre(look::tinta(), FONDO_PRESION, Color::from_rgb8(r8, g, b));
        let p = px(&ui.pixeles(&app), w, x, y);
        assert!(is(p, presion), "{p:?} contra {presion:?}");
    }

    #[test]
    fn a_click_never_reaches_the_terminal() {
        let mut app = con(plan_7());
        let p = medio(donde(&textos(&app), "GitHub, nativo"));
        let (_, status) = widgets_click(&mut app, p, VENTANA);
        assert_eq!(status, iced::event::Status::Captured);
        // Ni al divisor que tapa: dos paneles, uno sobre otro, parten la ventana a la altura de las hechas.
        app.tabs[0].root.split(100, crate::layout::Dir::Down, 7);
        let y = app.dividers()[0].rect.y;
        let aprieta = |app: &mut App, x: f32| {
            let p = Point::new(x, y);
            let (_, status) = widgets_click(app, p, VENTANA);
            for ev in [
                mouse::Event::CursorMoved { position: p },
                mouse::Event::ButtonPressed(mouse::Button::Left),
            ] {
                let _ = app.update(Message::Pointer(ev, status));
            }
            app.drag.is_some()
        };
        assert!(!aprieta(&mut app, p.x), "bajo la tarjeta");
        assert!(aprieta(&mut app, 300.0), "a su lado");
        // Fuera de la tarjeta, sí es de la terminal.
        let fuera = Point::new(300.0, 300.0);
        let (_, status) = widgets_click(&mut app, fuera, VENTANA);
        assert_eq!(status, iced::event::Status::Ignored);
    }

    #[test]
    fn a_click_on_it_closes_the_open_layer() {
        // Como un clic en un panel o en el encabezado (Ruling R1).
        for en in ["GitHub, nativo", "La ventana de ajustes"] {
            let mut app = con(plan_7());
            app.layers.open(Layer::Palette, app.now);
            clic(&mut app, en);
            assert_eq!(app.layers.top(), None, "{en}");
        }
    }

    #[test]
    fn closing_is_for_the_plan_and_every_tab() {
        let mut app = mesa(3, VENTANA);
        llega(&mut app, 100, Some(plan_7()));
        llega(&mut app, 101, Some(plan_7()));
        let mut otro = plan_7();
        (otro.id, otro.name) = ("otro".into(), "Otro plan".into());
        llega(&mut app, 102, Some(otro));
        let ve = |app: &mut App, tab: usize| {
            let _ = app.update(Message::SelectTab(tab));
            let t = textos(app);
            (hay(&t, "GitHub, nativo"), hay(&t, "Otro plan"))
        };
        assert_eq!(ve(&mut app, 1), (true, false));
        clic(&mut app, "×");
        assert_eq!(ve(&mut app, 1), (false, false));
        assert_eq!(ve(&mut app, 0), (false, false));
        assert_eq!(ve(&mut app, 2), (false, true));
        // «–» también la quita de ahí.
        clic(&mut app, "–");
        assert_eq!(ve(&mut app, 2), (false, false));
    }

    #[test]
    fn a_closed_plan_never_comes_back_alone() {
        let mut app = con(plan_7());
        clic(&mut app, "×");
        let mut card = plan_7();
        card.stuck = espera(BlockedKind::Permission, 0);
        llega(&mut app, 100, Some(card.clone()));
        assert!(app.plan_view().is_none(), "atorado");
        card.stuck = None;
        card.current = None;
        card.total = 7;
        llega(&mut app, 100, Some(card.clone()));
        assert!(app.plan_view().is_none(), "terminado");
        // Ni si el plugin se reinicia y lo manda otra vez.
        llega(&mut app, 100, None);
        llega(&mut app, 100, Some(card));
        assert!(app.plan_view().is_none(), "otra vez");
    }

    /// Dónde está la pastilla: su texto, en la barra.
    fn pastilla(app: &App) -> Option<String> {
        let barra = app.window.height - crate::chrome::FOOT;
        textos(app)
            .into_iter()
            .find(|(s, r)| r.y > barra && s.contains("/11"))
            .map(|(s, _)| s)
    }

    #[test]
    fn the_pill_reopens_the_card() {
        let mut app = con(plan_7());
        assert_eq!(pastilla(&app), None, "con la tarjeta a la vista");
        clic(&mut app, "–");
        assert!(app.plan_view().is_none());
        assert_eq!(pastilla(&app).as_deref(), Some("T8 · 7/11"));
        clic(&mut app, "T8 · 7/11");
        assert!(app.plan_view().is_some());
        assert_eq!(pastilla(&app), None);
        // Cerrada, ni la pastilla.
        clic(&mut app, "×");
        assert_eq!(pastilla(&app), None);
    }

    #[test]
    fn cmd_shift_e_hides_and_brings_back() {
        let mut app = con(plan_7());
        let ve = |app: &App| (app.plan_view().is_some(), pastilla(app).is_some());
        for esperado in [(false, true), (true, false), (false, true)] {
            let _ = app.action(Action::Plan);
            assert_eq!(ve(&app), esperado);
        }
        // Lo único que trae una cerrada. Vuelve completa, aunque se haya cerrado encogida.
        let id = plan_7().id;
        let _ = app.update(Message::VistaDePlan(id.clone(), Vista::Cerrada));
        assert_eq!(ve(&app), (false, false));
        let _ = app.action(Action::Plan);
        assert_eq!(ve(&app), (true, false));
        let _ = app.update(Message::VistaDePlan(id.clone(), Vista::Encogida));
        let _ = app.action(Action::Plan);
        assert_eq!(app.vista_de_plan(&id), Vista::Pastilla);
        // Sin plan a la vista, nada.
        let mut app = mesa(1, VENTANA);
        let _ = app.action(Action::Plan);
        assert!(app.vistas_de_plan.is_empty());
    }

    #[test]
    fn asking_for_the_plan_shows_it_over_an_open_layer() {
        // Una capa puede tapar la tarjeta entera: pedir el plan la cierra, con la pastilla o con el atajo.
        for con_atajo in [false, true] {
            let mut app = con(plan_7());
            let _ = app.update(Message::VistaDePlan(plan_7().id, Vista::Pastilla));
            app.layers.open(Layer::Palette, app.now);
            if con_atajo {
                let _ = app.action(Action::Plan);
            } else {
                clic(&mut app, "T8 · 7/11");
            }
            assert_eq!(app.layers.top(), None, "atajo: {con_atajo}");
            assert!(app.plan_view().is_some());
        }
        // Esconderla no toca la capa.
        let mut app = con(plan_7());
        app.layers.open(Layer::Palette, app.now);
        let _ = app.action(Action::Plan);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
    }

    #[test]
    fn a_small_window_shows_the_pill() {
        let mut app = mesa(1, Size::new(1200.0, 200.0));
        llega(&mut app, 100, Some(plan_7()));
        assert!(app.plan_view().is_none());
        assert!(pastilla(&app).is_some(), "aunque no esté escondida");
        // El atajo no la esconde, que ya no se ve: al agrandar la ventana, vuelve.
        let _ = app.action(Action::Plan);
        let _ = app.update(Message::Window(iced::window::Event::Resized(VENTANA)));
        assert!(app.plan_view().is_some());
        let _ = app.update(Message::VistaDePlan(plan_7().id, Vista::Cerrada));
        assert_eq!(pastilla(&app), None);
    }

    #[test]
    fn a_split_tab_shows_the_focused_pane_and_then_the_first() {
        let mut app = mesa(1, VENTANA);
        app.tabs[0].root.split(100, crate::layout::Dir::Right, 7);
        let mut otro = plan_7();
        otro.id = "otro".into();
        let ve = |app: &App| app.plan_a_la_vista().map(|c| c.id.clone());
        assert_eq!(ve(&app), None);
        llega(&mut app, 7, Some(otro));
        assert_eq!(
            ve(&app).as_deref(),
            Some("otro"),
            "el foco está en 100, que no tiene"
        );
        llega(&mut app, 100, Some(plan_7()));
        assert_eq!(ve(&app), Some(plan_7().id));
    }

    #[test]
    fn a_window_without_room_has_no_card() {
        for (w, h, hay_tarjeta) in [
            (1200.0, 560.0, true),
            (1200.0, 300.0, true),
            (1200.0, 200.0, false),
            (380.0, 560.0, false),
        ] {
            let mut app = mesa(1, Size::new(w, h));
            llega(&mut app, 100, Some(plan_7()));
            assert_eq!(app.plan_view().is_some(), hay_tarjeta, "{w} × {h}");
        }
        // Donde no caben las hechas, sale encogida, y sin ofrecer lo que no puede.
        let mut app = mesa(1, Size::new(1200.0, 300.0));
        llega(&mut app, 100, Some(plan_7()));
        let t = textos(&app);
        assert!(hay(&t, "La ventana de ajustes") && !hay(&t, "HECHAS"));
        assert!(!hay(&t, "↓ VER LAS 7 HECHAS"));
        // Tampoco si se encogió a mano.
        let _ = app.update(Message::VistaDePlan(plan_7().id, Vista::Encogida));
        assert!(!hay(&textos(&app), "↓ VER LAS 7 HECHAS"));
    }

    #[test]
    fn the_card_never_moves_the_layers() {
        // El campo de la paleta con el foco, y la tarjeta que llega y se va debajo.
        let mut app = mesa(1, VENTANA);
        app.layers.open(Layer::Palette, app.now);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, PALETTE));
        llega(&mut app, 100, Some(plan_7()));
        assert!(app.plan_view().is_some());
        assert!(ui.focused(&app, PALETTE));
        llega(&mut app, 100, None);
        assert!(ui.focused(&app, PALETTE));
    }

    /// El plan 7 con dos subagentes: el que construye la tarea que corre y el que revisa la anterior.
    fn con_agentes() -> PlanCard {
        let mut card = plan_7();
        card.agents = vec![
            trabaja("a1", "construye", 8, "corre cargo test --workspace"),
            trabaja("a2", "revisa", 7, "lee src/pagos/qr.rs"),
        ];
        card
    }

    #[test]
    fn a_card_without_agents_is_as_before() {
        let sin = con(plan_7());
        assert!(!hay(&textos(&sin), "AGENTES"));
        // Con ellos, cerrados, solo se agrega su título: lo demás dice lo mismo y en su lugar.
        let con_ellos = con(con_agentes());
        let (a, b) = (
            sin.tarjeta_rect().unwrap(),
            con_ellos.tarjeta_rect().unwrap(),
        );
        assert_eq!(b.h - a.h, TITULO_DE_LISTA);
        let mut dicho = dice(&con_ellos);
        let i = dicho
            .iter()
            .position(|s| s == "AGENTES")
            .expect("su título");
        assert_eq!(dicho.remove(i + 1), "2");
        dicho.remove(i);
        assert_eq!(dicho, dice(&sin));
        // Solo con el hilo, también.
        let mut card = plan_7();
        card.thread = vec![ThreadMsg {
            id: "s1:1".into(),
            at: AHORA - 60,
            way: Way::FromAgent,
            who: "revisa".into(),
            text: "Aprobado.".into(),
        }];
        assert!(hay(&textos(&con(card)), "AGENTES"));
    }

    #[test]
    fn the_agents_open_under_the_current_task() {
        let mut app = con(con_agentes());
        let id = plan_7().id;
        assert!(!hay(&textos(&app), "construye"), "empieza cerrada");
        let cerrada = app.tarjeta_rect().unwrap();
        clic(&mut app, "AGENTES");
        let t = textos(&app);
        let y = |s: &str| donde(&t, s).y;
        let orden = [
            "La ventana de ajustes",
            "AGENTES",
            "construye",
            "revisa",
            "FALTAN",
            "HECHAS",
        ];
        assert!(orden.map(y).is_sorted(), "{:?}", orden.map(y));
        // Crece lo que mide el bloque, y las hechas que no caben se cuentan.
        let card = con_agentes();
        let abierto = app.abierto(&id);
        let bloque = alto_del_bloque(&card.agents, &card.thread, &abierto, ROOM, app.ui_advance);
        let abierta = app.tarjeta_rect().unwrap();
        assert!(
            abierta.h <= cerrada.h + bloque,
            "{} {}",
            abierta.h,
            cerrada.h
        );
        assert!(hay(&t, "La capa partida") && !hay(&t, "El protocolo crece"));
        assert!(abierta.y + abierta.h <= VENTANA.height - crate::chrome::FOOT);
        // Dentro de la tarjeta, tras su sangría.
        let izq = VENTANA.width - 22.0 - W;
        for s in ["construye", "lee src/pagos/qr.rs", "12 min", "210 k tok"] {
            let r = donde(&t, s);
            assert!(r.x > izq + MARGEN + 22.0, "«{s}»: {r:?}");
            assert!(r.x + r.width <= izq + W - MARGEN + 0.5, "«{s}»: {r:?}");
        }
        // Un clic en un subagente abre su detalle ahí mismo.
        clic(&mut app, "construye");
        assert_eq!(app.sub_abierto, Some((id.clone(), "a1".into())));
        assert!(hay(&textos(&app), "INFORME"));
        // Y otro clic en el título la cierra.
        clic(&mut app, "AGENTES");
        assert!(!hay(&textos(&app), "construye"));
        assert_eq!(app.tarjeta_rect().unwrap(), cerrada);
        // En una ventana alta, con todo.
        let mut app = mesa(1, Size::new(1200.0, 900.0));
        llega(&mut app, 100, Some(con_agentes()));
        let cerrada = app.tarjeta_rect().unwrap();
        clic(&mut app, "AGENTES");
        let abierto = app.abierto(&id);
        let bloque = alto_del_bloque(&card.agents, &card.thread, &abierto, ROOM, app.ui_advance);
        assert_eq!(app.tarjeta_rect().unwrap().h, cerrada.h + bloque);
        assert!(hay(&textos(&app), "El protocolo crece"));
    }

    #[test]
    fn the_card_opens_its_agents_with_the_curve() {
        // En una ventana alta, donde todo cabe: crece lo que se ve del bloque, y se cierra igual.
        let mut app = mesa(1, Size::new(1200.0, 900.0));
        llega(&mut app, 100, Some(con_agentes()));
        let id = plan_7().id;
        let card = con_agentes();
        let cerrada = app.tarjeta_rect().unwrap().h;
        let abierto = app.abierto(&id);
        let bloque = alto_del_bloque(&card.agents, &card.thread, &abierto, ROOM, app.ui_advance);
        let _ = app.update(Message::AgentesDePlan(id.clone()));
        let t0 = app.now;
        assert_eq!(app.tarjeta_rect().unwrap().h, cerrada);
        let _ = app.update(Message::Frame(t0 + LENTO / 2));
        let medio = cerrada + bloque * look::sale(0.5);
        let h = app.tarjeta_rect().unwrap().h;
        assert!((h - medio).abs() <= 0.5, "{h} ≠ {medio}");
        assert!(app.moving());
        let _ = app.update(Message::Frame(t0 + LENTO));
        assert!((app.tarjeta_rect().unwrap().h - (cerrada + bloque)).abs() < 0.01);
        assert!(!app.moving());
        // De golpe con «reducir movimiento».
        app.reducir = true;
        let _ = app.update(Message::AgentesDePlan(id));
        assert_eq!(app.tarjeta_rect().unwrap().h, cerrada);
        assert!(!app.moving());
    }

    #[test]
    fn a_session_in_the_card_goes_to_its_tab() {
        let mut app = mesa(3, Size::new(1200.0, 900.0));
        let mut card = con_agentes();
        card.agents[1].kind = AgentKind::Session;
        card.agents[1].pane = Some(app.pane_ref(102));
        llega(&mut app, 100, Some(card));
        clic(&mut app, "AGENTES");
        clic(&mut app, "revisa");
        assert_eq!(app.active, 2);
    }

    #[test]
    fn a_quiet_agent_rings_the_agents_title() {
        let mut card = con_agentes();
        card.agents[1].last = AHORA - 6 * 60;
        let app = con(card.clone());
        let t = dice(&app);
        assert!(t.contains(&"2 · 1 quieto".to_owned()), "{t:?}");
        // El anillo ámbar, antes de la cuenta: la orilla en ámbar y el centro, la hoja.
        let r = donde(&textos(&app), "2 · 1 quieto");
        let pixels = render(app.view(), VENTANA);
        let at = |x: f32| px(&pixels, VENTANA.width, x, r.center_y());
        let x = r.x - SEC_GAP - NODO;
        let orilla: Vec<_> = (0..=NODO as u32 + 2)
            .map(|i| at(x - 1.0 + i as f32))
            .collect();
        assert!(
            orilla.iter().any(|p| cerca(*p, look::ambar())),
            "{orilla:?}"
        );
        assert!(
            cerca(at(x + NODO / 2.0), ALZADO),
            "{:?}",
            at(x + NODO / 2.0)
        );
        // Dos quietos; y sin ninguno, ni el anillo ni lo que dice.
        card.agents[0].last = AHORA - 6 * 60;
        assert!(hay(&textos(&con(card.clone())), "2 · 2 quietos"));
        card.agents[0].finished = Some(AHORA - 60);
        card.agents[1].last = AHORA - 60;
        let app = con(card);
        let t = dice(&app);
        let i = t.iter().position(|s| s == "AGENTES").unwrap();
        assert_eq!(t[i + 1], "2");
        let r = donde(&textos(&app), "AGENTES");
        let pixels = render(app.view(), VENTANA);
        let ambar = (r.x as u32..VENTANA.width as u32 - 22)
            .filter(|&x| {
                cerca(
                    px(&pixels, VENTANA.width, x as f32, r.center_y()),
                    look::ambar(),
                )
            })
            .count();
        assert_eq!(ambar, 0);
    }

    #[test]
    fn an_open_block_that_does_not_fit_shows_closed() {
        // Con su hilo, el bloque mide más que lo que las que faltan, abiertas, dejan para las hechas.
        let mut card = con_agentes();
        card.thread = vec![ThreadMsg {
            id: "s1:1".into(),
            at: AHORA - 60,
            way: Way::FromAgent,
            who: "revisa".into(),
            text: "Aprobado, con dos detalles.".into(),
        }];
        card.pending = faltan(9, 40);
        let mut app = mesa(1, VENTANA);
        llega(&mut app, 100, Some(card.clone()));
        clic(&mut app, "FALTAN");
        let antes = (dice(&app), app.tarjeta_rect());
        // Ganan las que faltan: el bloque no entra y se ve cerrado.
        clic(&mut app, "AGENTES");
        assert!(app.agentes_abiertos.contains(&card.id));
        assert_eq!((dice(&app), app.tarjeta_rect()), antes);
        // Al cerrarlas, entra, y las hechas se quedan con lo que sobra.
        clic(&mut app, "FALTAN");
        let t = textos(&app);
        assert!(hay(&t, "construye") && hay(&t, "Aprobado, con dos detalles."));
        let r = app.tarjeta_rect().unwrap();
        assert!(r.y + r.h <= VENTANA.height - crate::chrome::FOOT);
        // En una ventana baja, solo el título, aunque esté abierto; al crecer la ventana, se ve abierto.
        let baja = Size::new(1200.0, 330.0);
        let _ = app.update(Message::Window(iced::window::Event::Resized(baja)));
        let t = textos(&app);
        assert!(hay(&t, "AGENTES") && !hay(&t, "construye"), "{t:?}");
        let r = app.tarjeta_rect().unwrap();
        assert!(r.y + r.h <= baja.height - crate::chrome::FOOT);
        let _ = app.update(Message::Window(iced::window::Event::Resized(VENTANA)));
        assert!(hay(&textos(&app), "construye"));
    }

    #[test]
    fn the_open_agents_are_forgotten_with_their_plan() {
        let mut app = con(con_agentes());
        let id = plan_7().id;
        clic(&mut app, "AGENTES");
        // Se queda sin agentes: se olvida, y al volver ellos vuelven cerrados.
        llega(&mut app, 100, Some(plan_7()));
        assert!(app.agentes_abiertos.is_empty());
        llega(&mut app, 100, Some(con_agentes()));
        assert!(!hay(&textos(&app), "construye"));
        // Se va la tarjeta: también.
        let _ = app.update(Message::AgentesDePlan(id.clone()));
        llega(&mut app, 100, None);
        assert!(app.agentes_abiertos.is_empty());
        // Lo de su bloque, al llegar la tarjeta sin ello.
        llega(&mut app, 100, Some(con_agentes()));
        let _ = app.update(Message::AgentesDePlan(id.clone()));
        let _ = app.update(Message::VerSubagente(id.clone(), "a1".into()));
        let mut card = con_agentes();
        card.agents.remove(0);
        llega(&mut app, 100, Some(card));
        assert_eq!(app.sub_abierto, None);
        assert!(app.agentes_abiertos.contains(&id));
    }

    /// Guarda la orilla derecha de la ventana en PNG en la ruta de `TSUBA_PLAN_PNG`, a 2x, para compararla a ojo con
    /// el boceto: `TSUBA_PLAN_PNG=plan.png cargo test -p tsuba paints_the_plan -- --ignored`. `TSUBA_PLAN_CASO` elige
    /// cuál.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_plan() {
        const ZOOM: u32 = 2;
        crate::caras::tests::ghost_font_installed();
        let out = std::env::var("TSUBA_PLAN_PNG").expect("falta TSUBA_PLAN_PNG");
        let caso = std::env::var("TSUBA_PLAN_CASO").unwrap_or_default();
        let mut card = plan_7();
        if caso.contains("permiso") {
            card.stuck = espera(BlockedKind::Permission, 6);
        }
        if caso.contains("nota") {
            card.stuck = Some(Stuck::Note {
                text: "lista para que Javier la vea en la Mac y dé el OK para fusionar".into(),
            });
        }
        if caso.contains("empieza") {
            card.current = card.finished.first().map(|d| PlanTask {
                n: 1,
                title: d.title.clone(),
                started: Some(AHORA - 3 * 60),
            });
            card.pending = (2..)
                .zip(card.finished.drain(..).skip(1))
                .map(|(n, d)| PlanTask {
                    n,
                    title: d.title,
                    started: None,
                })
                .collect();
            card.total = 7;
        }
        let mut app = con(card);
        if caso.contains("abierta") {
            let _ = app.update(Message::FaltanDePlan(plan_7().id));
        }
        if caso.contains("encogida") {
            let id = plan_7().id;
            let _ = app.update(Message::VistaDePlan(id, Vista::Encogida));
        }
        let vista = app.view();
        let mut tree = Tree::new(vista.as_widget());
        let pixels = render_a(ZOOM, &Theme::Dark, &mut tree, vista, VENTANA);
        // La orilla derecha, con la tarjeta.
        let (w, h) = (380 * ZOOM, VENTANA.height as u32 * ZOOM);
        let ancho = VENTANA.width as u32 * ZOOM;
        let orilla: Vec<u8> = pixels
            .chunks_exact(ancho as usize * 4)
            .flat_map(|fila| &fila[(ancho - w) as usize * 4..])
            .copied()
            .collect();
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &orilla, w, h, color).unwrap();
    }
}
