//! El tablero del taisho (将), quien dirige varios planes: en qué anda cada uno, el contexto que le queda y qué espera
//! de ti (bocetos `tablero-taisho.html` y, lo que dice de cada plan, `taisho-descriptivo.html`). Lo manda un plugin
//! para el panel de quien manda (`FromPlugin::TaishoCard`) y va en el lugar de la tarjeta del plan (`plan_vista.rs`),
//! de la que toma la cabeza, el nombre y la raya. Mientras el taisho ofrece el mando, abajo va la lista de a quién
//! pasárselo.

use std::collections::HashSet;
use std::time::UNIX_EPOCH;

use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::Wrapping;
use iced::widget::{Column, canvas, column, container, row, scrollable, space, stack, text};
use iced::{Background, Center, Color, Element, Fill, Padding, Point, Rectangle, Size};
use tsuba_plugin::{
    BlockedKind, Choice, PlanAgent, PlanTask, Relief, RunState, Stage, Stuck, TaishoCard,
    TaishoPlan, ThreadMsg, ToPlugin,
};

use crate::agentes_vista::{
    self, FLECHA_GAP, a_medias, alto_del_bloque, bloque, flecha, quieto, quietos,
};
use crate::app::{App, Message};
use crate::dossier::{con_halo, con_halo_fuerte, lamina, linea, raya};
use crate::grabados::Grabado;
use crate::grid::PaneId;
use crate::header::{cells, cortar, text_width};
use crate::icons::icon;
use crate::idioma::t;
use crate::layers::barra;
use crate::look::{self, UI_FONT, UI_SIZE};
use crate::panel_vista::Fundido;
use crate::plan_vista::{
    self, CABECERA_H, CHECK, CHECK_ICONO, GAP, LINEA_MIN, MARGEN, NODO, TITULO, TITULO_H, VALOR,
    Vista, anillo, cabeza, hace_en, partido, placa, punto, que_espera, raya_con_nodo, sub, titulo,
};
use crate::status::{desde, field_text};
use crate::tocable::{self, ENCOGE_RENGLON, Tocable};

// Las medidas del boceto que no son las de la tarjeta del plan.

/// El tablero (`.tablero`), y el ancho de sus textos: sin el borde ni los márgenes.
const W: f32 = 400.0;
const ROOM: f32 = W - 2.0 - 2.0 * MARGEN;
/// El contexto (`.ctx`): lo de arriba, su renglón, lo de abajo y lo que separa sus partes.
const CTX_TOP: f32 = 16.0;
const CTX_BOTTOM: f32 = 14.0;
const CTX_GAP: f32 = 10.0;
/// Un plan (`.fila`), y cuántos se ven.
const FILA_H: f32 = 32.0;
const FILAS: usize = 6;
/// Lo que dice bajo su nombre (`.mas`): el renglón del nombre, más junto, cada uno de los suyos, su letra y lo de abajo
/// de todos.
const NOMBRE_H: f32 = 26.0;
const DETALLE_H: f32 = 17.0;
const DETALLE: f32 = 11.5;
const DETALLE_BOTTOM: f32 = 12.0;
/// La última línea (`.resumen`): lo de arriba de su raya, lo que hay entre las dos y lo de abajo.
const ULTIMA_TOP: f32 = 8.0;
const ULTIMA_GAP: f32 = 12.0;
const ULTIMA_BOTTOM: f32 = 14.0;
/// La lista del relevo (`fieldset`), en lugar de la última línea: lo de arriba de la pregunta, su alto y lo de abajo;
/// lo que van por fuera sus renglones, que miden lo que un plan, y cuántos agentes abiertos se ven.
const RELEVO_TOP: f32 = 12.0;
const PREGUNTA_H: f32 = 13.0;
const PREGUNTA_BOTTOM: f32 = 8.0;
const RELEVO_X: f32 = 6.0;
const CANDIDATOS: usize = 3;
/// «Pasar el mando» (`.pasar`): lo de arriba, su alto y lo de abajo, y el radio, que es también el del elegido.
const PASAR_TOP: f32 = 12.0;
const PASAR_H: f32 = 32.0;
const PASAR_BOTTOM: f32 = 16.0;
const RADIO: f32 = 6.0;

pub(crate) const KANJI: char = '将';
/// El samurái detrás (`.tablero::before`): lo que deja a cada lado de la placa (`inset`) y su opacidad.
const ARTE: Grabado = Grabado::Taisho;
const ARTE_MARGEN: f32 = 16.0;
const ARTE_ALPHA: f32 = 0.3;
/// Lo que se desplaza de los planes cuando no caben (`.planes`): el ancho de su barra.
const BARRA: f32 = 3.0;

/// Desde cuánto contexto usado es poco el que queda, en por ciento.
const POCO: f32 = 80.0;
/// Cuántos segundos se dice que acaba de tomar el mando.
const RECIEN: u64 = 10 * 60;

/// Un agente nuevo, entre a quién se le puede pasar el mando: así va en el botón.
const NUEVO: &str = "nuevo";

/// El tablero como va a verse.
struct Forma<'a> {
    /// El de quien manda.
    panel: PaneId,
    card: &'a TaishoCard,
    /// Los planes que se ven, en su orden, con lo que dice cada uno bajo su nombre.
    planes: Vec<(&'a TaishoPlan, Vec<Detalle>)>,
    /// Los planes que se ven con su bloque abierto, o abriéndose o cerrándose: lo que mide entero y cuánto se ve, de 0
    /// a 1.
    bloques: Vec<(&'a str, f32, f32)>,
    /// Si los planes no caben: el alto que les queda. Van en un `scrollable`, y lo demás se queda en su lugar.
    desplaza: Option<f32>,
}

/// De qué habla un renglón de un plan, en el orden en que se quedan si no caben todos.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Que {
    Espera,
    Corre,
    Sigue,
    /// La última que terminó, o cuándo terminó el plan.
    Hecha,
}

/// Un renglón bajo el nombre de un plan: lo que dice, su valor a la derecha y su color.
struct Detalle {
    que: Que,
    texto: String,
    valor: String,
    color: Color,
}

impl Forma<'_> {
    /// Lo que miden los planes con el bloque del abierto y el renglón que dice cuántos faltan, todo a la vista.
    fn alto_de_planes(&self) -> f32 {
        let mas = f32::from(u8::from(self.planes.len() < self.card.plans.len()));
        let planes: f32 = self.planes.iter().map(|(_, d)| alto_de_plan(d)).sum();
        let bloques: f32 = self.bloques.iter().map(|(_, alto, t)| alto * t).sum();
        planes + bloques + mas * FILA_H
    }

    fn size(&self) -> Size {
        let planes = self.desplaza.unwrap_or_else(|| self.alto_de_planes());
        Size::new(W, alto(planes, oferta(self.card)))
    }
}

/// Con qué id se guarda cómo se ve un tablero, entre los de los planes (`App::vistas_de_plan`).
pub(crate) fn llave(card: &TaishoCard) -> String {
    format!("taisho:{}", card.id)
}

impl App {
    /// El tablero de la pestaña activa, aunque esté escondido.
    pub(crate) fn taisho_a_la_vista(&self) -> Option<&TaishoCard> {
        self.de_la_pestana(&self.taishos).map(|(_, card)| card)
    }

    /// El tablero que va en la barra de abajo: el escondido y el que no cabe, como `plan_en_la_barra`. El cerrado, solo
    /// mientras ofrece el mando: si no, la persona no se enteraría.
    pub(crate) fn taisho_en_la_barra(&self) -> Option<(PaneId, &TaishoCard)> {
        let (panel, card) = self.de_la_pestana(&self.taishos)?;
        let cerrado = self.vista_de_plan(&llave(card)) == Vista::Cerrada;
        let calla = cerrado && oferta(card).is_none();
        (!calla && self.forma_del_tablero().is_none()).then_some((panel, card))
    }

    /// El tablero, si se ve y cabe en la ventana.
    fn forma_del_tablero(&self) -> Option<Forma<'_>> {
        let (panel, card) = self.de_la_pestana(&self.taishos)?;
        let vista = self.vista_de_plan(&llave(card));
        let libre = self.libre();
        if matches!(vista, Vista::Pastilla | Vista::Cerrada) || W > libre.width {
            return None;
        }
        let planes = caben(card, libre.height)?;
        let tablero = llave(card);
        let abierto = self.plan_abierto.get(&tablero);
        let bloques = planes
            .iter()
            .filter(|plan| con_agentes(plan))
            .filter_map(|plan| {
                let es = Some(&plan.id) == abierto;
                let llave = agentes_vista::llave(&tablero, &plan.id);
                let t = self.agentes_mov.abierto(&llave, es, self.now);
                (t > 0.0).then(|| {
                    let (agentes, hilo) = (&plan.agents, &plan.thread);
                    let abierto = self.abierto(&plan.id);
                    let alto = alto_del_bloque(agentes, hilo, &abierto, W - 2.0, self.ui_advance);
                    (plan.id.as_str(), alto, t)
                })
            })
            .collect();
        // El que se abre no se recorta.
        let abierto = planes
            .iter()
            .find(|plan| Some(&plan.id) == abierto && con_agentes(plan))
            .map(|plan| plan.id.as_str());
        let mut forma = Forma {
            panel,
            card,
            planes: planes.into_iter().map(|plan| (plan, Vec::new())).collect(),
            bloques,
            desplaza: None,
        };
        // Mientras se elige a quién darle el mando, los planes solo llevan su nombre.
        if oferta(card).is_none() {
            for (plan, detalles) in &mut forma.planes {
                *detalles = self.detalles(plan);
            }
            // En una ventana baja, cada plan dice menos: primero se va lo que ya hizo. El abierto no se recorta.
            for hasta in [Some(Que::Sigue), Some(Que::Corre), Some(Que::Espera), None] {
                if forma.size().height <= libre.height {
                    break;
                }
                for (plan, detalles) in &mut forma.planes {
                    if Some(plan.id.as_str()) != abierto {
                        detalles.retain(|d| Some(d.que) <= hasta);
                    }
                }
            }
        }
        // Si aun así no cabe, los planes se desplazan en lo que queda.
        let sobra = forma.size().height - libre.height;
        if sobra > 0.0 {
            forma.desplaza = Some(forma.alto_de_planes() - sobra);
        }
        Some(forma)
    }

    /// En qué anda `plan`, con palabras: lo que espera de ti, la tarea que corre, la que sigue y la última que terminó.
    fn detalles(&self, plan: &TaishoPlan) -> Vec<Detalle> {
        let (hora, lang) = (self.hora, self.lang);
        let hace = |since| desde(since, hora, lang);
        let tarea = |clave, title: &str| t(lang, clave).replace("{tarea}", &field_text(title));
        let nombre = |tarea: &PlanTask| match &*tarea.title {
            "" => format!("T{}", tarea.n),
            title => title.to_owned(),
        };
        let mut v = Vec::new();
        let mut dice = |que, texto, valor, color| {
            v.push(Detalle {
                que,
                texto,
                valor,
                color,
            });
        };
        match &plan.stuck {
            Some(Stuck::Note { text }) if !text.trim().is_empty() => {
                let advance = self.ui_advance * DETALLE / UI_SIZE;
                for renglon in partido(&field_text(text), advance, cabe(0.0)) {
                    dice(Que::Espera, renglon, String::new(), look::ambar());
                }
            }
            // Sin nota, al menos cuál es.
            Some(Stuck::Note { .. }) => {
                if let Some(actual) = &plan.current {
                    let cual = tarea("detenida", &nombre(actual));
                    dice(Que::Espera, cual, String::new(), look::ambar());
                }
            }
            Some(Stuck::Waiting { kind, since }) => {
                let clave = match kind {
                    BlockedKind::Permission => "pide-permiso",
                    BlockedKind::Auth => "pide-sesion",
                    BlockedKind::Question | BlockedKind::None => "pregunta",
                };
                let agente = plan.agent.as_deref().and_then(|a| self.our_pane(a));
                let valor = if self.volvio_igual(agente, *kind) {
                    String::new()
                } else {
                    hace(*since)
                };
                dice(Que::Espera, t(lang, clave).to_owned(), valor, look::ambar());
            }
            None => {}
        }
        if let (Some(actual), Some(stage)) = (&plan.current, plan.stage) {
            let clave = match stage {
                Stage::Building => "construye",
                Stage::Reviewing => "en-revision",
                Stage::Fixing => "corrige",
            };
            let va = actual.started.map_or_else(String::new, hace);
            dice(Que::Corre, tarea(clave, &nombre(actual)), va, look::suave());
        }
        if let Some(sigue) = plan.next.as_ref().filter(|s| !s.is_empty()) {
            dice(
                Que::Sigue,
                tarea("sigue", sigue),
                String::new(),
                look::apagado(),
            );
        }
        if listo(plan) {
            let hace = hace_en("hace", "ahora", &hace(plan.updated), lang);
            dice(
                Que::Hecha,
                t(lang, "termino").to_owned(),
                hace,
                look::apagado(),
            );
        } else if let Some(hecha) = plan.last.as_ref().filter(|h| !h.title.is_empty()) {
            let ahora = hora.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let tardo = hecha
                .secs
                .map_or_else(String::new, |s| hace(ahora.saturating_sub(s.max(60))));
            dice(
                Que::Hecha,
                tarea("hecha", &hecha.title),
                tardo,
                look::apagado(),
            );
        }
        v
    }

    pub(crate) fn tamano_del_tablero(&self) -> Option<Size> {
        self.forma_del_tablero().map(|forma| forma.size())
    }

    pub(crate) fn taisho_view(&self) -> Option<Element<'_, Message>> {
        let forma = self.forma_del_tablero()?;
        Some(self.en_su_lugar(self.tablero(forma)))
    }

    /// A quién se le pasaría el mando de `card`: a quien eligió la persona o, de entrada, a un agente nuevo.
    fn elegido(&self, card: &TaishoCard) -> &str {
        self.relevo_elegido
            .get(&card.id)
            .map_or(NUEVO, String::as_str)
    }

    /// Un clic en la lista del relevo del tablero `id`, si todavía se ofrece a ese.
    pub(crate) fn elegir_relevo(&mut self, id: String, opcion: String) {
        let card = self.taisho_a_la_vista().filter(|card| card.id == id);
        if card.is_some_and(|card| se_ofrece(card, &opcion)) {
            self.relevo_elegido.insert(id, opcion);
        }
    }

    /// Cambiaron los tableros: si uno se fue, o a quien se eligió en él ya no se le puede pasar el mando, se olvida a
    /// quién se eligió. Aunque vuelva, no se elige solo: la persona ya pudo leer «Agente nuevo».
    pub(crate) fn revisar_relevos(&mut self) {
        let taishos = &self.taishos;
        self.relevo_elegido.retain(|id, opcion| {
            let mut cards = taishos.values().map(|(_, card)| card);
            cards.any(|card| card.id == *id && se_ofrece(card, opcion))
        });
    }

    /// Un clic en el plan `plan` del tablero `tablero`: abre sus agentes y cierra los del que estuviera abierto; si era
    /// ese, lo cierra. Los dos se mueven a la vez.
    pub(crate) fn abrir_plan_del_tablero(&mut self, tablero: String, plan: String) {
        let (now, reducir) = (self.now, self.reducir);
        let antes = if self.plan_abierto.get(&tablero) == Some(&plan) {
            self.plan_abierto.remove(&tablero)
        } else {
            self.plan_abierto.insert(tablero.clone(), plan.clone())
        };
        if let Some(antes) = antes {
            let llave = agentes_vista::llave(&tablero, &antes);
            self.agentes_mov.abrir(llave, true, false, now, reducir);
        }
        if self.plan_abierto.get(&tablero) == Some(&plan) {
            let llave = agentes_vista::llave(&tablero, &plan);
            self.agentes_mov.abrir(llave, false, true, now, reducir);
        }
    }

    /// Cambiaron los tableros o las tarjetas de plan: se olvida lo abierto de los planes que ya no están o que se
    /// quedaron sin agentes ni hilo, y los mensajes y los subagentes que ya no están, en ningún tablero ni en ninguna
    /// tarjeta. Aunque vuelvan, vuelven cerrados.
    pub(crate) fn revisar_agentes(&mut self) {
        let taishos = &self.taishos;
        let tableros = taishos.values().flat_map(|(_, card)| &card.plans);
        let tableros = tableros.map(|p| (p.id.as_str(), &p.agents[..], &p.thread[..]));
        let tarjetas = self.planes.values();
        let tarjetas = tarjetas.map(|(_, c)| (c.id.as_str(), &c.agents[..], &c.thread[..]));
        let planes: Vec<(&str, &[PlanAgent], &[ThreadMsg])> = tableros.chain(tarjetas).collect();
        self.plan_abierto.retain(|tablero, plan| {
            let mut suyos = taishos.values().filter(|(_, card)| llave(card) == *tablero);
            suyos.any(|(_, card)| card.plans.iter().any(|p| p.id == *plan && con_agentes(p)))
        });
        let tarjetas = &self.planes;
        self.agentes_abiertos.retain(|plan| {
            let mut cards = tarjetas.values().map(|(_, card)| card);
            cards.any(|card| card.id == *plan && plan_vista::con_agentes(card))
        });
        self.hilos_abiertos
            .retain(|plan| planes.iter().any(|(id, ..)| id == plan));
        self.mensajes_abiertos.retain(|mensaje| {
            let mut hilos = planes.iter().flat_map(|(_, _, hilo)| hilo.iter());
            hilos.any(|m| m.id == *mensaje)
        });
        let sigue = |(plan, agente): &(String, String)| {
            let mut suyos = planes.iter().filter(|(id, ..)| id == plan);
            suyos.any(|(_, agentes, _)| agentes.iter().any(|a| a.id == *agente))
        };
        if !self.sub_abierto.as_ref().is_none_or(sigue) {
            self.sub_abierto = None;
        }
        // Lo que se mueve de lo que ya no está tampoco se guarda.
        let mut llaves: HashSet<String> = planes
            .iter()
            .map(|(id, ..)| agentes_vista::llave("hilo", id))
            .collect();
        for (_, card) in taishos.values() {
            let tablero = llave(card);
            let suyos = card.plans.iter().filter(|p| con_agentes(p));
            llaves.extend(suyos.map(|p| agentes_vista::llave(&tablero, &p.id)));
        }
        let tarjetas = self.planes.values().map(|(_, card)| card);
        let tarjetas = tarjetas.filter(|card| plan_vista::con_agentes(card));
        llaves.extend(tarjetas.map(|card| agentes_vista::llave("agentes", &card.id)));
        let agentes: HashSet<&str> = planes
            .iter()
            .flat_map(|(_, agentes, _)| agentes.iter().map(|a| a.id.as_str()))
            .collect();
        self.agentes_mov.podar(&llaves, &agentes);
    }

    /// «Pasar el mando» del tablero `id`: va al plugin que lo mandó. No apaga el botón: si el plugin no hace caso,
    /// porque a ese ya no se le puede pasar, hay que poder elegir a otro; y del segundo clic se cuida él.
    pub(crate) fn pasar_el_mando(&mut self, id: &str) {
        let Some((panel, card)) = self.de_la_pestana(&self.taishos) else {
            return;
        };
        if card.id != id || oferta(card).is_none() {
            return;
        }
        let button = format!("relevo:{id}:{}", self.elegido(card));
        let layer = "taisho".into();
        let (plugin, _) = &self.taishos[&panel];
        self.plugins
            .send_to(plugin, &ToPlugin::Clicked { layer, button });
    }

    fn tablero<'a>(&'a self, forma: Forma<'a>) -> Element<'a, Message> {
        let (advance, lang) = (self.ui_advance, self.lang);
        let size = forma.size();
        let Forma {
            panel,
            card,
            planes,
            bloques,
            desplaza,
        } = forma;
        let mut c: Column<'_, Message> = column![
            cabeza(format!("{KANJI} · Taisho"), &llave(card), self.reducir),
            titulo(&field_text(&card.title), van(card), ROOM, advance),
            sub(
                &cuantos(card, lang),
                Some(card.started),
                ROOM,
                self.hora,
                advance,
                lang
            ),
            contexto(card.ctx, advance, lang),
        ];
        // Con la nota ya bajo su plan, la última línea no la repite.
        let nota_a_la_vista = planes.iter().any(|(plan, detalles)| {
            matches!(plan.stuck, Some(Stuck::Note { .. }))
                && detalles.iter().any(|d| d.que == Que::Espera)
        });
        let llave = llave(card);
        let mut filas: Column<'a, Message> = column![].width(Fill);
        for (plan, detalles) in &planes {
            let plan: &TaishoPlan = plan;
            let abre = bloques.iter().find(|(id, ..)| *id == plan.id);
            let giro = abre.map_or(0.0, |(_, _, t)| *t);
            filas = filas.push(fila(plan, detalles, &llave, giro, self));
            if let Some((_, alto, t)) = abre {
                let abierto = self.abierto(&plan.id);
                let (agentes, hilo) = (&plan.agents, &plan.thread);
                let b = bloque(&plan.id, agentes, hilo, &abierto, W - 2.0, self);
                filas = filas.push(a_medias(b, *alto, *t));
            }
        }
        if planes.len() < card.plans.len() {
            let faltan = card.plans.len() - planes.len();
            let mas = t(lang, "y-mas").replace("{n}", &faltan.to_string());
            filas = filas.push(
                container(linea(mas, UI_FONT, TITULO, TITULO_H, look::apagado(), 1.0))
                    .height(FILA_H)
                    .align_y(Center)
                    .padding(Padding::ZERO.left(MARGEN + CHECK + GAP)),
            );
        }
        c = match desplaza {
            Some(alto) => {
                let fina = Scrollbar::new().width(BARRA).scroller_width(BARRA);
                c.push(
                    scrollable(filas)
                        .direction(Direction::Vertical(fina))
                        .height(alto)
                        .style(|_, _| barra(1.0)),
                )
            }
            None => c.push(filas),
        };
        c = match oferta(card) {
            Some(relevo) => c.push(lista(
                card,
                relevo,
                self.elegido(card),
                advance,
                lang,
                self.reducir,
            )),
            None => c.push(
                column![
                    raya(ROOM, 1.0, look::linea_suave()),
                    space().height(ULTIMA_GAP),
                    valor(
                        self.ultima(panel, card, !nota_a_la_vista),
                        VALOR,
                        look::suave()
                    ),
                ]
                .padding(Padding::from([0.0, MARGEN]).top(ULTIMA_TOP)),
            ),
        };
        let dentro = Size::new(size.width - 2.0, size.height - 2.0);
        placa(size, fondo(dentro), c)
    }

    /// Lo que el tablero de quien manda en `panel` necesita de ti: lo que te espera desde hace más, sea él o uno de sus
    /// planes, y, si nada, en qué va el relevo. Mientras se ofrece el mando, la lista va en su lugar y solo la dice la
    /// pastilla. La nota de un plan se dice tal cual, salvo que ya se lea en otro lado (`con_nota`).
    pub(crate) fn ultima(&self, panel: PaneId, card: &TaishoCard, con_nota: bool) -> String {
        let (hora, lang) = (self.hora, self.lang);
        let advance = self.ui_advance * VALOR / UI_SIZE;
        // `nombre` en el `hueco` de `frase`, cortado para que quepa lo demás.
        let con = |frase: &str, hueco: &str, nombre: &str| {
            let resto = cells(frase) - cells(hueco);
            let nombre = cortar(
                &field_text(nombre),
                advance,
                ROOM - text_width(resto, advance),
            );
            frase.replace(hueco, &nombre)
        };
        // Quién espera, en qué panel y desde cuándo. Una nota no lo dice: cuenta el último cambio de su plan. El taisho
        // no es un plan y su tarjeta no trae cuándo cambió: la suya cuenta desde que empezó.
        let el = card.stuck.iter().map(|stuck| {
            let nombre = t(lang, "el-taisho");
            (stuck, nombre, Some(panel), card.started)
        });
        let planes = card.plans.iter().filter_map(|p| {
            let agente = p.agent.as_deref().and_then(|a| self.our_pane(a));
            Some((p.stuck.as_ref()?, p.name.as_str(), agente, p.updated))
        });
        let esperan = el.chain(planes).map(|(stuck, nombre, panel, cambio)| {
            let since = match stuck {
                Stuck::Waiting { since, .. } => *since,
                Stuck::Note { .. } => cambio,
            };
            (since, stuck, nombre, panel)
        });
        let cuantos = esperan.clone().count();
        if let Some((since, stuck, nombre, panel)) = esperan.min_by_key(|(since, ..)| *since) {
            let frase = match stuck {
                _ if cuantos > 1 => {
                    t(lang, "te-esperan").replace("{n}", &(cuantos - 1).to_string())
                }
                Stuck::Note { text } if con_nota && !text.trim().is_empty() => {
                    return cortar(&field_text(text), advance, ROOM);
                }
                Stuck::Waiting { kind, .. } if !self.volvio_igual(panel, *kind) => {
                    let hace = desde(since, hora, lang);
                    hace_en("te-espera-hace", "te-espera", &hace, lang)
                }
                _ => t(lang, "te-espera").to_owned(),
            };
            return con(&frase, "{plan}", nombre);
        }
        if card.ctx.is_some_and(poco) && card.relief.is_none() {
            return t(lang, "preparando-el-relevo").to_owned();
        }
        match card.relief.as_ref().map(|r| r.chosen.as_deref()) {
            Some(None) => return t(lang, "a-quien-el-mando").to_owned(),
            Some(Some("")) => return t(lang, "esperando-al-nuevo").to_owned(),
            Some(Some(agente)) => return con(t(lang, "esperando-a"), "{agente}", agente),
            None => {}
        }
        let ahora = hora.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let parados: Vec<_> = card
            .plans
            .iter()
            .flat_map(|plan| plan.agents.iter().map(move |a| (plan, a)))
            .filter(|(_, a)| quieto(a, ahora))
            .collect();
        match parados[..] {
            [] => {}
            [(plan, agente)] => {
                // Su papel, en un tercio del renglón a lo más: lo demás es para el nombre del plan.
                let papel = cortar(&field_text(&agente.role), advance, ROOM / 3.0);
                let frase = t(lang, "quieto-uno")
                    .replace("{agente}", &papel)
                    .replace("{t}", &desde(agente.last, hora, lang));
                return con(&frase, "{plan}", &plan.name);
            }
            _ => return t(lang, "quietos").replace("{n}", &parados.len().to_string()),
        }
        match card.taken {
            Some(taken) if ahora.saturating_sub(taken) < RECIEN => {
                let hace = desde(taken, hora, lang);
                hace_en("tomo-el-mando-hace", "tomo-el-mando-ahora", &hace, lang)
            }
            _ => t(lang, "nada-te-espera").to_owned(),
        }
    }

    /// Si el agente de `panel` sigue esperando lo mismo que cuando volvió la app: no se sabe desde cuándo.
    fn volvio_igual(&self, panel: Option<PaneId>, kind: BlockedKind) -> bool {
        panel
            .and_then(|id| self.al_volver.get(&id))
            .is_some_and(|v| v.es(RunState::Blocked, kind))
    }
}

/// El relevo de `card`, mientras espera que la persona elija.
pub(crate) fn oferta(card: &TaishoCard) -> Option<&Relief> {
    card.relief.as_ref().filter(|r| r.chosen.is_none())
}

/// Los agentes abiertos que se ven en la lista, en el orden en que llegan.
fn candidatos(relevo: &Relief) -> &[Choice] {
    &relevo.choices[..relevo.choices.len().min(CANDIDATOS)]
}

/// Si en el tablero `card` se puede elegir `opcion`, `nuevo` o una sesión.
fn se_ofrece(card: &TaishoCard, opcion: &str) -> bool {
    let libre = |c: &Choice| c.id == opcion && !c.busy;
    oferta(card).is_some_and(|r| opcion == NUEVO || candidatos(r).iter().any(libre))
}

/// Lo que mide un plan con lo que dice bajo su nombre.
fn alto_de_plan(detalles: &[Detalle]) -> f32 {
    match detalles.len() {
        0 => FILA_H,
        n => NOMBRE_H + n as f32 * DETALLE_H + DETALLE_BOTTOM,
    }
}

/// Lo que mide el tablero, con su borde: `planes` es lo de sus planes y el renglón que dice cuántos faltan.
fn alto(planes: f32, relevo: Option<&Relief>) -> f32 {
    let abajo = match relevo {
        Some(relevo) => {
            let opciones = (1 + candidatos(relevo).len()) as f32 * FILA_H;
            let pregunta = 1.0 + RELEVO_TOP + PREGUNTA_H + PREGUNTA_BOTTOM;
            pregunta + opciones + PASAR_TOP + PASAR_H + PASAR_BOTTOM
        }
        None => ULTIMA_TOP + 1.0 + ULTIMA_GAP + VALOR + ULTIMA_BOTTOM,
    };
    CABECERA_H + CTX_TOP + VALOR + CTX_BOTTOM + planes + abajo + 2.0
}

/// Los planes que se ven en `libre` px de alto, en su orden; `None` si el tablero no cabe. Son los primeros `FILAS`.
/// Con la lista del relevo se ven menos antes que irse a la barra, donde no se podría pasar el mando; y como entonces
/// ninguna línea dice quién espera a la persona, esos son los últimos en esconderse.
fn caben(card: &TaishoCard, libre: f32) -> Option<Vec<&TaishoPlan>> {
    let relevo = oferta(card);
    // Con más de los que caben, el renglón que dice cuántos faltan.
    let todas = card.plans.len().min(FILAS + 1);
    let n = if alto(todas as f32 * FILA_H, relevo) <= libre {
        FILAS
    } else {
        let filas = (libre - alto(0.0, Some(relevo?))) / FILA_H;
        if filas < 1.0 {
            return None;
        }
        // Uno de los renglones es el que dice cuántos faltan.
        filas as usize - 1
    };
    let mut planes: Vec<(usize, &TaishoPlan)> = card.plans.iter().enumerate().collect();
    if relevo.is_some() {
        planes.sort_by_key(|(_, plan)| plan.stuck.is_none());
    }
    planes.truncate(n);
    planes.sort_by_key(|(i, _)| *i);
    Some(planes.into_iter().map(|(_, plan)| plan).collect())
}

/// Cuántos planes lleva: «3 planes».
pub(crate) fn cuantos(card: &TaishoCard, lang: &str) -> String {
    match card.plans.len() {
        1 => t(lang, "un-plan").to_owned(),
        n => t(lang, "n-planes").replace("{n}", &n.to_string()),
    }
}

/// Cuántas tareas van de las de todos sus planes, también los que no se ven: «17/23».
pub(crate) fn van(card: &TaishoCard) -> String {
    let hechas: u64 = card.plans.iter().map(|p| u64::from(p.done)).sum();
    let total: u64 = card.plans.iter().map(|p| u64::from(p.total)).sum();
    format!("{hechas}/{total}")
}

/// Una parte del contexto, en por ciento, como se lee.
fn por_ciento(parte: f32) -> f32 {
    (parte.clamp(0.0, 1.0) * 100.0).round()
}

/// Si con `ctx` usado queda poco.
pub(crate) fn poco(ctx: f32) -> bool {
    por_ciento(ctx) >= POCO
}

/// Lo que queda con `ctx` usado: «queda 14 %».
pub(crate) fn queda(ctx: f32, lang: &str) -> String {
    t(lang, "queda").replace("{n}", &(100.0 - por_ciento(ctx)).to_string())
}

/// El grabado llena el alto de la placa con `ARTE_MARGEN` arriba y abajo, anclado abajo a la derecha, sin pasar del
/// ancho (como `inset: 16px; background: right bottom / contain`). `dentro` es la placa sin su borde.
fn lugar_del_grabado(dentro: Size) -> Rectangle {
    let (iw, ih) = ARTE.tamano();
    let caja = Size::new(
        dentro.width - 2.0 * ARTE_MARGEN,
        dentro.height - 2.0 * ARTE_MARGEN,
    );
    // Lo más grande que cabe sin deformarse, a px enteros.
    let escala = (caja.width / iw).min(caja.height / ih);
    let (w, h) = ((iw * escala).round(), (ih * escala).round());
    Rectangle::new(
        Point::new(ARTE_MARGEN + caja.width - w, ARTE_MARGEN + caja.height - h),
        Size::new(w, h),
    )
}

/// El samurái, en `lugar_del_grabado`, que se va hacia abajo y hacia las letras.
fn fondo<'a>(dentro: Size) -> Element<'a, Message> {
    let lugar = lugar_del_grabado(dentro);
    stack![
        space(),
        lamina(ARTE, lugar, ARTE_ALPHA),
        canvas(Fundido::tablero(lugar)).width(Fill).height(Fill),
    ]
    .width(Fill)
    .height(Fill)
    .clip(true)
    .into()
}

/// Un texto de la derecha o de 11 px, que puede caer sobre el grabado.
fn valor<'a>(texto: String, alto: f32, color: Color) -> Element<'a, Message> {
    con_halo_fuerte(texto, UI_FONT, VALOR, alto, color, look::alzado())
}

/// «contexto», la raya con lo usado y lo que queda; con poco, en ámbar. Si no se sabe, la raya vacía y «—».
fn contexto<'a>(ctx: Option<f32>, advance: f32, lang: &str) -> Element<'a, Message> {
    let advance = advance * VALOR / UI_SIZE;
    let rotulo = t(lang, "contexto");
    let queda = ctx.map_or_else(|| "—".to_owned(), |ctx| queda(ctx, lang));
    let w = |s: &str| text_width(cells(s), advance);
    let room = ROOM - w(rotulo) - w(&queda) - 2.0 * CTX_GAP;
    let (letra, tramo, nodo) = if ctx.is_some_and(poco) {
        let ambar = look::ambar();
        (ambar, ambar, ambar)
    } else {
        (look::suave(), look::linea_fuerte(), look::oxido())
    };
    let raya = match ctx {
        Some(ctx) => raya_con_nodo(room, por_ciento(ctx) / 100.0, tramo, nodo),
        None => raya(room, 1.0, look::linea_suave()),
    };
    row![
        valor(rotulo.to_owned(), VALOR, letra),
        raya,
        // Los anchos van redondeados hacia arriba: lo que sobra queda a la izquierda del valor.
        container(valor(queda, VALOR, letra)).align_right(Fill),
    ]
    .spacing(CTX_GAP)
    .align_y(Center)
    .height(CTX_TOP + VALOR + CTX_BOTTOM)
    // Centrado en su renglón: la raya es más alta que las letras, y con los dos márgenes se correría hacia abajo.
    .padding(Padding::from([0.0, MARGEN]).top(CTX_TOP - CTX_BOTTOM))
    .into()
}

/// Si el plan terminó.
fn listo(plan: &TaishoPlan) -> bool {
    plan.total > 0 && plan.done >= plan.total
}

/// Si `plan` tiene un bloque que abrir: sus agentes o su hilo.
fn con_agentes(plan: &TaishoPlan) -> bool {
    !plan.agents.is_empty() || !plan.thread.is_empty()
}

/// Un plan: su punto o su ✓, su nombre, cuántas van y en qué anda. Sin `detalles`, en qué anda va junto a la cuenta. Un
/// clic abre sus agentes, si los tiene, con la flecha junto a su nombre, girada lo que se ve su bloque (`giro`); si no,
/// lleva a su agente. Con uno quieto y sin nada que espere de ti, lo dice, con el anillo ámbar.
fn fila<'a>(
    plan: &TaishoPlan,
    detalles: &[Detalle],
    tablero: &str,
    giro: f32,
    app: &App,
) -> Element<'a, Message> {
    let (advance, lang) = (app.ui_advance, app.lang);
    let ahora = app
        .hora
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let van = format!("{}/{}", plan.done, plan.total);
    let sin_avisos = plan.total == 0;
    let listo = listo(plan);
    let espera = plan.stuck.is_some();
    let quieto = !espera && quietos(&plan.agents, ahora) > 0;
    let dice = match (&plan.stuck, &plan.current) {
        _ if sin_avisos => t(lang, "sin-avisos").to_owned(),
        _ if quieto => format!("{} · {van}", t(lang, "quieto")),
        _ if !detalles.is_empty() => van,
        (Some(Stuck::Waiting { kind, .. }), _) => format!("{} · {van}", que_espera(*kind, lang)),
        _ if listo => format!("{} · {van}", t(lang, "listo").to_lowercase()),
        (_, Some(tarea)) => format!("T{} · {van}", tarea.n),
        (_, None) => van,
    };
    let (nombre, color) = match espera {
        true => (look::ambar(), look::ambar()),
        false if listo || sin_avisos => (look::suave(), look::suave()),
        false => (look::tinta(), look::suave()),
    };
    let marca = if espera {
        punto(NODO, look::ambar())
    } else if quieto {
        anillo(NODO, look::ambar())
    } else if listo {
        icon("check", CHECK_ICONO, look::verde())
    } else if sin_avisos {
        // Sin avisos no se sabe si corre: el óxido lo diría.
        punto(NODO, look::tenue())
    } else {
        punto(NODO, look::oxido())
    };
    let textos = [(&*plan.name, nombre), (&*dice, color)];
    let abre = con_agentes(plan);
    let nombre = renglon(marca, textos, abre.then_some(giro), look::alzado(), advance);
    let clic = if abre {
        Some(Message::AbrirPlanDelTablero(
            tablero.to_owned(),
            plan.id.clone(),
        ))
    } else {
        plan.agent.clone().map(Message::IrAlAgente)
    };
    let alto = if detalles.is_empty() {
        FILA_H
    } else {
        NOMBRE_H
    };
    let dentro = column![container(nombre).height(alto)]
        .extend(detalles.iter().map(|d| detalle(d, advance)));
    // El que abre un bloque y el que lleva a su agente responden como un renglón (`.fila:hover`); el que no hace nada
    // queda quieto, sin realce ni mano (H5).
    let dentro = container(dentro).padding([0.0, MARGEN]);
    if clic.is_some() {
        let renglon = Tocable::new(dentro, tocable::renglon(look::tinta(), look::tinta()))
            .width(Fill)
            .height(alto_de_plan(detalles))
            .on_press(clic)
            .reducir(app.reducir);
        Element::new(renglon)
    } else {
        dentro.width(Fill).height(alto_de_plan(detalles)).into()
    }
}

/// Lo que le queda a un renglón bajo el nombre de un plan, con un valor de `valor` px a la derecha.
fn cabe(valor: f32) -> f32 {
    let junto = if valor > 0.0 { valor + 2.0 * GAP } else { 0.0 };
    ROOM - CHECK - GAP - junto
}

/// Un renglón bajo el nombre de un plan, alineado con él.
fn detalle<'a>(d: &Detalle, advance: f32) -> Element<'a, Message> {
    let advance = advance * DETALLE / UI_SIZE;
    let w = text_width(cells(&d.valor), advance);
    let texto = cortar(&d.texto, advance, cabe(w));
    let letra =
        |s: String, color| con_halo_fuerte(s, UI_FONT, DETALLE, DETALLE_H, color, look::alzado());
    let mut fila = row![space().width(CHECK), letra(texto, d.color)]
        .spacing(GAP)
        .height(DETALLE_H);
    if !d.valor.is_empty() {
        fila = fila
            .push(space::horizontal())
            .push(letra(d.valor.clone(), d.color));
    }
    fila.into()
}

/// Lo de un renglón sobre `fondo`: su marca, su nombre, que se corta si no cabe, con la flecha si abre algo (lo que
/// gira, `giro`), la raya y su valor.
fn renglon<'a>(
    marca: Element<'a, Message>,
    [(nombre, tinta), (valor, color)]: [(&str, Color); 2],
    giro: Option<f32>,
    fondo: Color,
    advance: f32,
) -> Element<'a, Message> {
    let w = text_width(cells(valor), advance * VALOR / UI_SIZE);
    let advance = advance * TITULO / UI_SIZE;
    let flecha_w = giro.map_or(0.0, |_| FLECHA_GAP + CHECK_ICONO);
    let room = ROOM - CHECK - 3.0 * GAP - LINEA_MIN - w - flecha_w;
    let nombre = cortar(&field_text(nombre), advance, room);
    let nombre = row![con_halo(nombre, UI_FONT, TITULO, TITULO_H, tinta, fondo)]
        .push(giro.map(flecha))
        .spacing(FLECHA_GAP)
        .align_y(Center);
    row![
        container(marca).center_x(CHECK),
        nombre,
        raya(Fill, 1.0, look::linea_suave()),
        con_halo_fuerte(valor.to_owned(), UI_FONT, VALOR, TITULO_H, color, fondo),
    ]
    .spacing(GAP)
    .align_y(Center)
    .height(Fill)
    .into()
}

/// «¿A quién le paso el mando?»: un agente nuevo, los abiertos y el botón. `elegido` es `nuevo` o una sesión.
fn lista<'a>(
    card: &TaishoCard,
    relevo: &Relief,
    elegido: &str,
    advance: f32,
    lang: &str,
    reducir: bool,
) -> Element<'a, Message> {
    let pregunta = t(lang, "a-quien-el-mando");
    let fila = |opcion: &str, nombre: &str, libre: Option<f32>| {
        let elegir = Message::RelevoElegir(card.id.clone(), opcion.to_owned());
        let libre = libre.map(|libre| (libre, elegir));
        candidato(nombre, libre, opcion == elegido, advance, lang, reducir)
    };
    let mut c = column![
        raya(Fill, 1.0, look::linea_suave()),
        container(linea(
            pregunta,
            UI_FONT,
            TITULO,
            PREGUNTA_H,
            look::tinta(),
            1.0
        ))
        .padding(
            Padding::from([0.0, MARGEN])
                .top(RELEVO_TOP)
                .bottom(PREGUNTA_BOTTOM)
        ),
        fila(NUEVO, t(lang, "agente-nuevo"), Some(1.0)),
    ];
    for choice in candidatos(relevo) {
        let libre = (!choice.busy).then_some(choice.free);
        c = c.push(fila(&choice.id, &choice.name, libre));
    }
    let pasar = text(t(lang, "pasar-el-mando"))
        .font(UI_FONT)
        .size(TITULO)
        .wrapping(Wrapping::None)
        .color(look::negro());
    let boton = Tocable::new(container(pasar).center(Fill), tocable::principal())
        .width(Fill)
        .height(PASAR_H)
        .radio(RADIO)
        .on_press(Some(Message::PasarElMando(card.id.clone())))
        .reducir(reducir);
    c.push(container(Element::new(boton)).padding(Padding::from([0.0, MARGEN]).top(PASAR_TOP)))
        .into()
}

/// Un agente de la lista, como el renglón de un plan: el contexto que tiene libre y lo que manda un clic en él. Sin
/// eso está ocupado: apagado y sin punto, y un clic no hace nada, así que queda quieto (H5). El que se puede elegir
/// responde como una opción (`tocable::opcion`), y el elegido cruza en `MEDIO` al negro de la terminal, que ya no se
/// enciende (`tocable::quieto`).
fn candidato<'a>(
    nombre: &str,
    libre: Option<(f32, Message)>,
    elegido: bool,
    advance: f32,
    lang: &str,
    reducir: bool,
) -> Element<'a, Message> {
    let (tinta, color, marca) = match &libre {
        None => (look::apagado(), look::apagado(), space().into()),
        Some(_) if elegido => (look::tinta(), look::suave(), punto(NODO, look::tinta())),
        Some(_) => (look::tinta(), look::suave(), hueco()),
    };
    let fondo = if elegido {
        look::terminal(1.0)
    } else {
        look::alzado()
    };
    let (valor, clic) = match libre {
        None => (t(lang, "trabajando").to_owned(), None),
        Some((libre, clic)) => {
            let n = por_ciento(libre).to_string();
            (t(lang, "n-libre").replace("{n}", &n), Some(clic))
        }
    };
    let textos = [(nombre, tinta), (&*valor, color)];
    let dentro =
        container(renglon(marca, textos, None, fondo, advance)).padding([0.0, MARGEN - RELEVO_X]);
    let fila: Element<'a, Message> = match clic {
        Some(clic) => {
            let nada = tocable::nada();
            let elegida =
                tocable::quieto(look::terminal(1.0), nada, look::tinta()).encoge(ENCOGE_RENGLON);
            let estilo = tocable::opcion(nada, tinta, tinta).encoge(ENCOGE_RENGLON);
            let fila = Tocable::new(dentro, estilo)
                .elegida(elegida, elegido)
                .width(Fill)
                .height(FILA_H)
                .radio(RADIO)
                .on_press(Some(clic))
                .reducir(reducir);
            Element::new(fila)
        }
        None => dentro
            .width(Fill)
            .height(FILA_H)
            .style(move |_| container::Style {
                background: elegido.then_some(Background::Color(fondo)),
                border: iced::border::rounded(RADIO),
                ..container::Style::default()
            })
            .into(),
    };
    container(fila).padding([0.0, RELEVO_X]).into()
}

/// El punto de uno que se puede elegir: solo el contorno.
fn hueco<'a>() -> Element<'a, Message> {
    container(space())
        .width(NODO)
        .height(NODO)
        .style(|_| {
            let borde = iced::border::rounded(NODO / 2.0).width(1.0);
            container::Style::default().border(borde.color(look::linea_fuerte()))
        })
        .into()
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::{Id, Operation, Tree, operation};
    use iced::advanced::{Layout, Shell, clipboard};
    use iced::{Theme, Vector, mouse};
    use tsuba_plugin::{AgentKind, FromPlugin, PlanAgent, PlanDone, ThreadMsg, Way};

    use super::*;
    use crate::agentes_vista::alto_del_bloque;
    use crate::agentes_vista::tests::asentar;
    use crate::bindings::Action;
    use crate::header::tests::{headless, is, px, render, render_a};
    use crate::layers::Layer;
    use crate::look::tests::poner;
    use crate::look::{ALZADO, AMBER, INK, NEGRO, RUST};
    use crate::look::{LENTO, MEDIO, RAPIDO};
    use crate::palette::PALETTE;
    use crate::palette::tests::Ui;
    use crate::panel_proyecto::tests::{donde, hay, textos};
    use crate::plan_vista::tests::{self as plan, VENTANA, mesa, plan_7};
    use crate::sheet_spec::tests::{click_in, widgets_click};
    use crate::tema::contraste;
    use crate::tema::tests::los_14;
    use crate::tocable::tests::{Viva, mano as tocable_mano};
    use crate::tocable::{ENCOGE, FONDO_ENCIMA, FONDO_PRESION};

    /// El reloj de `mesa`.
    const AHORA: u64 = 1_797_001_200;

    fn un_plan(name: &str, done: u32, total: u32, current: Option<u32>) -> TaishoPlan {
        TaishoPlan {
            name: name.into(),
            done,
            total,
            current: current.map(|n| PlanTask {
                n,
                title: format!("tarea {n}"),
                started: None,
            }),
            stage: None,
            next: None,
            last: None,
            updated: AHORA - 3 * 60,
            agent: None,
            stuck: None,
            ..Default::default()
        }
    }

    fn espera(kind: BlockedKind, min: u64) -> Option<Stuck> {
        plan::espera(kind, min)
    }

    fn nota(text: &str) -> Option<Stuck> {
        Some(Stuck::Note { text: text.into() })
    }

    /// El del boceto, «Al mando»: tres planes, uno que espera y uno que terminó.
    pub(crate) fn al_mando() -> TaishoCard {
        let mut caja = un_plan("Corte de caja", 6, 9, Some(7));
        caja.stuck = espera(BlockedKind::Permission, 6);
        TaishoCard {
            id: "2026-12-12-kiosko".into(),
            title: "kiosko-api".into(),
            started: AHORA - 2 * 3600,
            taken: None,
            ctx: Some(0.42),
            stuck: None,
            plans: vec![
                un_plan("Pagos con QR", 3, 6, Some(4)),
                caja,
                un_plan("Impresora", 8, 8, None),
            ],
            relief: None,
        }
    }

    /// El del boceto, «El mando pasó».
    fn el_mando_paso() -> TaishoCard {
        TaishoCard {
            started: AHORA - 5 * 3600,
            taken: Some(AHORA - 60),
            ctx: Some(0.04),
            plans: vec![
                un_plan("Pagos con QR", 5, 6, Some(6)),
                un_plan("Corte de caja", 7, 9, Some(8)),
                un_plan("Impresora", 8, 8, None),
            ],
            ..al_mando()
        }
    }

    fn al_mando_de(id: &str) -> TaishoCard {
        TaishoCard {
            id: id.into(),
            ..al_mando()
        }
    }

    fn agente(id: &str, name: &str, free: f32) -> Choice {
        Choice {
            id: id.into(),
            name: name.into(),
            free,
            busy: false,
        }
    }

    /// El del boceto, «El relevo»: dos agentes libres y uno que trabaja.
    fn el_relevo() -> TaishoCard {
        let qr = Choice {
            busy: true,
            ..agente("s-qr", "claude · qr", 0.4)
        };
        TaishoCard {
            taken: None,
            ctx: Some(0.86),
            relief: Some(Relief {
                choices: vec![
                    agente("s-pruebas", "claude · pruebas", 0.88),
                    agente("s-docs", "claude · docs", 0.62),
                    qr,
                ],
                chosen: None,
            }),
            ..el_mando_paso()
        }
    }

    /// `card` para el panel `pane`, como lo manda el plugin.
    pub(crate) fn llega(app: &mut App, pane: PaneId, card: Option<TaishoCard>) {
        let pane = app.pane_ref(pane);
        let card = card.map(Box::new);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::TaishoCard { pane, card },
        ));
    }

    fn con(card: TaishoCard) -> App {
        let mut app = mesa(1, VENTANA);
        llega(&mut app, 100, Some(card));
        app
    }

    /// Los textos del tablero, de arriba abajo, con su lugar.
    fn dice(app: &App) -> Vec<(String, Rectangle)> {
        let Size { width, height } = app.window;
        let mut t = textos(app);
        t.retain(|(_, r)| {
            r.x > width - W - 22.0 && r.y > 54.0 && r.y < height - crate::chrome::FOOT
        });
        t.sort_by(|(_, a), (_, b)| {
            (a.center_y().round(), a.x)
                .partial_cmp(&(b.center_y().round(), b.x))
                .unwrap()
        });
        t
    }

    /// Un clic en el texto `en`, y lo que se mueve, ya en su lugar.
    fn clic(app: &mut App, en: &str) {
        let r = donde(&textos(app), en);
        let size = app.window;
        click_in(app, r.center(), size);
        asentar(app);
    }

    fn cerca(p: [u8; 3], c: Color) -> bool {
        let [r, g, b, _] = c.into_rgba8();
        p.iter().zip([r, g, b]).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    /// Si el texto `en` va en ámbar. Sus trazos son de menos de 1 px y ninguno llega a su color: cuenta el matiz del px
    /// más claro, que en el ámbar lleva mucho menos azul que rojo y en la tinta y sus tonos, casi igual.
    fn en_ambar(app: &App, en: &str) -> bool {
        let r = donde(&dice(app), en);
        let pixels = render(app.view(), app.window);
        let [rojo, _, azul] = (r.y as u32..(r.y + r.height) as u32)
            .flat_map(|y| (r.x as u32..(r.x + r.width) as u32).map(move |x| (x, y)))
            .map(|(x, y)| px(&pixels, app.window.width, x as f32, y as f32).map(u32::from))
            .max_by_key(|p| p.iter().sum::<u32>())
            .unwrap();
        assert!(rojo > 80, "no hay texto: {rojo}");
        3 * azul < 2 * rojo
    }

    /// Los textos de la barra de abajo.
    fn barra(app: &App) -> Vec<String> {
        let pie = app.window.height - crate::chrome::FOOT;
        let t = textos(app).into_iter().filter(|(_, r)| r.y > pie);
        t.map(|(s, _)| s).collect()
    }

    /// Lo que ha recibido el plugin `name` de la capa del taisho.
    fn recibio(app: &App, name: &str) -> Vec<String> {
        let sent = app.plugins.sent.borrow();
        let de = sent
            .iter()
            .filter(|(to, _)| to.as_deref().is_none_or(|to| to == name));
        de.filter_map(|(_, msg)| match msg {
            ToPlugin::Clicked { layer, button } if layer == "taisho" => Some(button.clone()),
            _ => None,
        })
        .collect()
    }

    /// Quién está elegido en la lista del relevo: el único renglón sobre el negro de la terminal.
    fn elegido(app: &App) -> String {
        let t = dice(app);
        let pixels = render(app.view(), app.window);
        let pregunta = donde(&t, "¿A quién le paso el mando?").y;
        let boton = donde(&t, "Pasar el mando").y;
        // A 3 px de la orilla de cada renglón, antes de su marca.
        let x = app.window.width - W - 22.0 + 1.0 + 6.0 + 3.0;
        let negros: Vec<_> = t
            .iter()
            .filter(|(_, r)| r.y > pregunta + 10.0 && r.y < boton - 10.0 && r.x < x + 60.0)
            .filter(|(_, r)| cerca(px(&pixels, app.window.width, x, r.center_y()), NEGRO))
            .collect();
        assert_eq!(negros.len(), 1, "{negros:?}");
        negros[0].0.clone()
    }

    /// El color del punto del renglón de `plan`.
    fn punto_de(app: &App, plan: &str) -> [u8; 3] {
        let r = donde(&dice(app), plan);
        let pixels = render(app.view(), app.window);
        // Del texto, 8 px a la izquierda y la mitad de los 14 de su marca.
        px(&pixels, app.window.width, r.x - 15.0, r.center_y())
    }

    #[test]
    fn it_reads_like_the_mock() {
        let app = con(al_mando());
        let t: Vec<_> = dice(&app).into_iter().map(|(s, _)| s).collect();
        assert_eq!(
            t,
            [
                "–",
                "×",
                "将 · TAISHO",
                "kiosko-api",
                "17/23",
                "3 planes · empezó hace 2 h",
                "contexto",
                "queda 58 %",
                "Pagos con QR",
                "T4 · 3/6",
                "Corte de caja",
                "6/9",
                "Te pide un permiso",
                "6 min",
                "Impresora",
                "8/8",
                "Terminó",
                "hace 3 min",
                "Corte de caja te espera hace 6 min.",
            ]
        );
        assert!(cerca(punto_de(&app, "Pagos con QR"), RUST));
        assert!(cerca(punto_de(&app, "Corte de caja"), AMBER));
        for (texto, ambar) in [
            ("Corte de caja", true),
            ("Te pide un permiso", true),
            ("Pagos con QR", false),
            ("T4 · 3/6", false),
            ("queda 58 %", false),
            ("Corte de caja te espera hace 6 min.", false),
        ] {
            assert_eq!(en_ambar(&app, texto), ambar, "{texto}");
        }
        // 400 px, a 22 de la derecha y 54 de arriba, y los 259 de alto del boceto, más los dos renglones de abajo de su nombre.
        let pixels = render(app.view(), VENTANA);
        let dentro = |x: f32, y: f32| cerca(px(&pixels, VENTANA.width, x, y), ALZADO);
        let (izq, der) = (VENTANA.width - W - 22.0, VENTANA.width - 22.0);
        assert!(!dentro(izq - 2.0, 60.0) && dentro(izq + 3.0, 60.0));
        assert!(dentro(der - 3.0, 60.0) && !dentro(der + 2.0, 60.0));
        assert!(!dentro(izq + 5.0, 52.0) && dentro(izq + 5.0, 57.0));
        assert!(dentro(izq + 5.0, 54.0 + 302.0) && !dentro(izq + 5.0, 54.0 + 306.0));
    }

    /// El del boceto `taisho-descriptivo.html`, el tercero.
    fn con_detalles() -> TaishoCard {
        let mut card = al_mando();
        let tarea = |n, title: &str, min: u64| {
            Some(PlanTask {
                n,
                title: title.into(),
                started: Some(AHORA - min * 60),
            })
        };
        let hecha = |title: &str, min: u64| {
            Some(PlanDone {
                title: title.into(),
                secs: Some(min * 60),
                failed: false,
            })
        };
        let [qr, caja, impresora] = &mut card.plans[..] else {
            panic!("son tres");
        };
        qr.current = tarea(4, "Leer el código", 12);
        qr.stage = Some(Stage::Building);
        qr.next = Some("Cobrar sin conexión".into());
        qr.last = hecha("La pantalla del QR", 48);
        caja.current = tarea(7, "Las propinas", 6);
        caja.stuck = nota("¿El corte lleva las propinas?");
        caja.next = Some("El cierre del día".into());
        caja.last = hecha("Contar el efectivo", 25);
        impresora.updated = AHORA - 40 * 60;
        impresora.last = hecha("El cierre", 10);
        card
    }

    /// Los px de la placa de `app` en `r`, contados desde su esquina de arriba a la derecha, que no son el fondo.
    fn tinta(app: &App, r: Rectangle) -> usize {
        let t = app.tarjeta_rect().unwrap();
        let pixels = render(app.view(), app.window);
        let en = |x: u32, y: u32| {
            let (x, y) = (t.x + t.w - r.x - x as f32, t.y + r.y + y as f32);
            px(&pixels, app.window.width, x, y)
        };
        (0..r.width as u32)
            .flat_map(|x| (0..r.height as u32).map(move |y| (x, y)))
            .filter(|&(x, y)| !cerca(en(x, y), ALZADO))
            .count()
    }

    #[test]
    fn the_engraving_follows_the_plate() {
        // Llena el alto con 16 px arriba y abajo, anclado abajo a la derecha; en una placa alta, lo que deja el ancho.
        let r = lugar_del_grabado(Size::new(398.0, 300.0));
        assert_eq!((r.y, r.y + r.height), (16.0, 284.0));
        assert_eq!(r.x + r.width, 382.0);
        let (iw, ih) = ARTE.tamano();
        assert!((r.width / r.height - iw / ih).abs() < 0.01);
        let r = lugar_del_grabado(Size::new(398.0, 900.0));
        assert!(r.width <= 366.0);
        assert_eq!(r.y + r.height, 884.0);
        // Dibujado: nada en los 16 px de abajo ni en los de la derecha, y el casco, a 16 px de arriba.
        for alto in [600.0, 900.0] {
            let mut app = mesa(1, Size::new(1200.0, alto));
            llega(&mut app, 100, Some(con_detalles()));
            let h = app.tarjeta_rect().unwrap().h;
            let abajo = Rectangle::new(Point::new(18.0, h - 16.0), Size::new(150.0, 14.0));
            let derecha = Rectangle::new(Point::new(2.0, 60.0), Size::new(14.0, h - 80.0));
            assert_eq!((tinta(&app, abajo), tinta(&app, derecha)), (0, 0), "{alto}");
            let encima = Rectangle::new(Point::new(18.0, h - 60.0), Size::new(150.0, 40.0));
            assert!(tinta(&app, encima) > 100, "{alto}: {}", tinta(&app, encima));
        }
        // En una placa baja tampoco se corta: arriba de sus 16 px no hay nada y debajo, el casco. Se mira a la izquierda
        // de las cajas de «–» y «×», que llegan a 65 px de la orilla.
        let mut card = al_mando();
        card.plans.truncate(1);
        let app = con(card);
        let cielo = Rectangle::new(Point::new(70.0, 2.0), Size::new(150.0, 13.0));
        let casco = Rectangle::new(Point::new(70.0, 17.0), Size::new(150.0, 30.0));
        assert_eq!(tinta(&app, cielo), 0);
        assert!(tinta(&app, casco) > 30, "{}", tinta(&app, casco));
    }

    /// Un subagente que trabaja en la tarea `task`: lleva 12 min y hizo algo hace 30 s.
    pub(crate) fn trabaja(id: &str, role: &str, task: u32, doing: &str) -> PlanAgent {
        PlanAgent {
            id: id.into(),
            role: role.into(),
            task: Some(task),
            doing: doing.into(),
            started: AHORA - 12 * 60,
            last: AHORA - 30,
            tokens: Some(210_000),
            ..PlanAgent::default()
        }
    }

    const QR: &str = "2026-12-12-qr";
    const CAJA: &str = "2026-12-12-caja";

    /// El del boceto `tablero-agentes.html`: QR con dos agentes y su hilo, y Caja con uno, que ya no espera.
    fn con_agentes() -> TaishoCard {
        let mut card = al_mando();
        let [qr, caja, _] = &mut card.plans[..] else {
            panic!("son tres");
        };
        qr.id = QR.into();
        qr.agents = vec![
            trabaja("a1", "construye", 4, "corre cargo test --workspace"),
            trabaja("a2", "revisa", 3, "lee src/pagos/qr.rs"),
        ];
        qr.thread = vec![ThreadMsg {
            id: "s1:1".into(),
            at: AHORA - 60,
            way: Way::FromAgent,
            who: "revisa".into(),
            text: "Aprobado, con dos detalles.".into(),
        }];
        caja.id = CAJA.into();
        caja.stuck = None;
        caja.agents = vec![trabaja("a3", "construye", 7, "escribe src/caja/corte.rs")];
        card
    }

    /// Una ventana donde el tablero con un plan abierto cabe entero.
    const ALTA: Size = Size::new(1200.0, 800.0);

    fn en_alta(card: TaishoCard) -> App {
        let mut app = mesa(1, ALTA);
        llega(&mut app, 100, Some(card));
        app
    }

    /// La última línea, y que va abajo de la placa: el alto que se pide es el que se dibuja.
    fn al_pie(app: &App) -> String {
        let t = dice(app);
        let (ultima, r) = t.last().unwrap();
        let placa = app.tarjeta_rect().unwrap();
        assert!(
            (placa.y + placa.h - r.y - r.height - 15.0).abs() < 1.0,
            "{ultima}: {r:?} en {placa:?}"
        );
        ultima.clone()
    }

    /// Los px de donde va la flecha del plan `plan`: tras su nombre, a `FLECHA_GAP`, a la altura de su centro.
    fn flecha_de(app: &App, plan: &str) -> Vec<[u8; 3]> {
        let nombre = donde(&dice(app), plan);
        let pixels = render(app.view(), app.window);
        let x0 = nombre.x + nombre.width + FLECHA_GAP;
        let y0 = nombre.center_y() - CHECK_ICONO / 2.0;
        let lado = CHECK_ICONO as u32;
        (0..lado)
            .flat_map(|y| (0..lado).map(move |x| (x, y)))
            .map(|(x, y)| px(&pixels, app.window.width, x0 + x as f32, y0 + y as f32))
            .collect()
    }

    #[test]
    fn a_click_on_a_plan_opens_its_agents_and_closes_the_other() {
        let mut app = en_alta(con_agentes());
        let ve = |app: &App| {
            let t = dice(app);
            [
                "corre cargo test --workspace",
                "Aprobado, con dos detalles.",
                "escribe src/caja/corte.rs",
            ]
            .map(|s| hay(&t, s))
        };
        assert_eq!(ve(&app), [false; 3]);
        // La flecha va junto al nombre de los que tienen agentes; Impresora no lleva.
        let mut sin = con_agentes();
        for plan in &mut sin.plans {
            (plan.agents, plan.thread) = (Vec::new(), Vec::new());
        }
        let sin = en_alta(sin);
        for (plan, lleva) in [
            ("Pagos con QR", true),
            ("Corte de caja", true),
            ("Impresora", false),
        ] {
            assert_eq!(
                flecha_de(&app, plan) != flecha_de(&sin, plan),
                lleva,
                "{plan}"
            );
        }
        let cerrado = app.tarjeta_rect().unwrap().h;
        clic(&mut app, "Pagos con QR");
        assert_eq!(ve(&app), [true, true, false]);
        // Bajo su renglón, antes del plan que sigue; y la placa crece lo que mide el bloque.
        let t = dice(&app);
        let y = |s: &str| donde(&t, s).y;
        assert!(y("Pagos con QR") < y("corre cargo test --workspace"));
        assert!(y("Aprobado, con dos detalles.") < y("Corte de caja"));
        let qr = &con_agentes().plans[0];
        let bloque = alto_del_bloque(
            &qr.agents,
            &qr.thread,
            &app.abierto(QR),
            W - 2.0,
            app.ui_advance,
        );
        let abierto = app.tarjeta_rect().unwrap().h;
        assert!(
            (abierto - cerrado - bloque).abs() < 0.01,
            "{cerrado} + {bloque} ≠ {abierto}"
        );
        assert_eq!(al_pie(&app), "Nada te espera.");
        // Otro plan cierra el primero.
        clic(&mut app, "Corte de caja");
        assert_eq!(ve(&app), [false, false, true]);
        al_pie(&app);
        // Y otra vez, se cierra.
        clic(&mut app, "Corte de caja");
        assert_eq!(ve(&app), [false; 3]);
        assert_eq!(app.tarjeta_rect().unwrap().h, cerrado);
        assert!(app.plan_abierto.is_empty());
    }

    /// Lo que mide el bloque de `qr` en `app` con los mensajes de antes del hilo vistos `hilo`, de 0 a 1.
    fn bloque_de_qr(app: &App, qr: &TaishoPlan, hilo: f32) -> f32 {
        let abierto = crate::agentes_vista::Abierto {
            hilo,
            ..app.abierto(QR)
        };
        alto_del_bloque(&qr.agents, &qr.thread, &abierto, W - 2.0, app.ui_advance)
    }

    /// Lo que mandan `mensajes`, ya en su lugar: sin moverse. Cada mensaje trae su instante, que en las pruebas va
    /// detrás del de los cuadros que se adelantan; así cada fase empieza quieta.
    fn de_golpe(app: &mut App, mensajes: impl IntoIterator<Item = Message>) {
        app.reducir = true;
        for m in mensajes {
            let _ = app.update(m);
        }
        app.reducir = false;
    }

    #[test]
    fn the_accordion_opens_in_220_ms_with_the_curve() {
        let mut card = con_agentes();
        card.plans[0].thread.insert(
            0,
            ThreadMsg {
                id: "s1:0".into(),
                at: AHORA - 120,
                way: Way::ToAgent,
                who: "revisa".into(),
                text: "Revisa la tarea 3.".into(),
            },
        );
        let tablero = llave(&card);
        let nuevo = || en_alta(card.clone());
        let abrir = |plan: &str| Message::AbrirPlanDelTablero(tablero.clone(), plan.into());
        let alto = |app: &App| app.tarjeta_rect().unwrap().h;
        let caja = |app: &App| donde(&dice(app), "Corte de caja").y;
        let mut app = nuevo();
        let cerrado = alto(&app);
        let caja_cerrado = caja(&app);
        let bloque = bloque_de_qr(&app, &card.plans[0], 0.0);
        let previo = bloque_de_qr(&app, &card.plans[0], 1.0) - bloque;
        assert!(previo > 0.0);
        let _ = app.update(abrir(QR));
        let t0 = app.now;
        assert_eq!(alto(&app), cerrado);
        assert!(app.moving());
        // A la mitad del tiempo, lo que dice la curva: ya más de la mitad.
        let _ = app.update(Message::Frame(t0 + LENTO / 2));
        let medio = cerrado + bloque * look::sale(0.5);
        assert!(
            (alto(&app) - medio).abs() <= 0.5,
            "{} ≠ {medio}",
            alto(&app)
        );
        assert!(alto(&app) > cerrado + bloque / 2.0);
        assert!(app.moving());
        // El plan de abajo baja lo que se ve del bloque, no lo que mide.
        assert!((caja(&app) - caja_cerrado - bloque * look::sale(0.5)).abs() <= 0.5);
        let _ = app.update(Message::Frame(t0 + LENTO));
        assert!((alto(&app) - (cerrado + bloque)).abs() < 0.01);
        assert!(!app.moving());
        assert_eq!(al_pie(&app), "Nada te espera.");
        // «2 mensajes» abre el de antes igual.
        let mut app = nuevo();
        de_golpe(&mut app, [abrir(QR)]);
        let _ = app.update(Message::AbrirHilo(QR.into()));
        let t1 = app.now;
        let _ = app.update(Message::Frame(t1 + LENTO / 2));
        let medio = cerrado + bloque + previo * look::sale(0.5);
        assert!(
            (alto(&app) - medio).abs() <= 0.5,
            "{} ≠ {medio}",
            alto(&app)
        );
        let _ = app.update(Message::Frame(t1 + LENTO));
        assert!((alto(&app) - (cerrado + bloque + previo)).abs() < 0.01);
        assert!(hay(&dice(&app), "Revisa la tarea 3."));
        assert!(!app.moving());
        // Y se cierra igual, desde abajo.
        let mut app = nuevo();
        de_golpe(&mut app, [abrir(QR), Message::AbrirHilo(QR.into())]);
        let _ = app.update(abrir(QR));
        let t2 = app.now;
        let _ = app.update(Message::Frame(t2 + LENTO / 2));
        let medio = cerrado + (bloque + previo) * (1.0 - look::sale(0.5));
        assert!(
            (alto(&app) - medio).abs() <= 0.5,
            "{} ≠ {medio}",
            alto(&app)
        );
        let _ = app.update(Message::Frame(t2 + LENTO));
        assert_eq!(alto(&app), cerrado);
        assert!(!app.moving());
        // Abrir otro cierra éste a la vez: los dos se mueven.
        let mut app = nuevo();
        de_golpe(&mut app, [abrir(QR)]);
        let _ = app.update(abrir(CAJA));
        let t3 = app.now;
        let _ = app.update(Message::Frame(t3 + LENTO / 2));
        let t = dice(&app);
        assert!(hay(&t, "corre cargo test --workspace") && hay(&t, "escribe src/caja/corte.rs"));
        let _ = app.update(Message::Frame(t3 + LENTO));
        let t = dice(&app);
        assert!(!hay(&t, "corre cargo test --workspace") && hay(&t, "escribe src/caja/corte.rs"));
    }

    #[test]
    fn the_arrow_turns_with_the_accordion() {
        // Sola: cerrada apunta a la derecha (más alta que ancha) y abierta, abajo (más ancha que alta).
        let caja = |t: f32| {
            let lado = Size::new(CHECK_ICONO, CHECK_ICONO);
            let pixels = render(flecha(t), lado);
            let tinta: Vec<(u32, u32)> = (0..lado.height as u32)
                .flat_map(|y| (0..lado.width as u32).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    px(&pixels, lado.width, x as f32, y as f32)
                        .iter()
                        .any(|&c| c > 40)
                })
                .collect();
            let ancho =
                tinta.iter().map(|p| p.0).max().unwrap() - tinta.iter().map(|p| p.0).min().unwrap();
            let alto =
                tinta.iter().map(|p| p.1).max().unwrap() - tinta.iter().map(|p| p.1).min().unwrap();
            (ancho, alto)
        };
        let (ancho, alto) = caja(0.0);
        assert!(alto > ancho, "cerrada: {ancho}×{alto}");
        let (ancho, alto) = caja(1.0);
        assert!(ancho > alto, "abierta: {ancho}×{alto}");
        // Cerrada apunta a la derecha y no a la izquierda: su tinta, en el renglón de en medio, cae a la derecha del
        // centro; abierta, en la columna de en medio, cae abajo.
        let lado = CHECK_ICONO as u32;
        let centro = CHECK_ICONO / 2.0;
        let tinta_en = |t: f32, de: &dyn Fn(u32) -> (u32, u32)| {
            let pixels = render(flecha(t), Size::new(CHECK_ICONO, CHECK_ICONO));
            let hay: Vec<u32> = (0..lado)
                .filter(|&i| {
                    let (x, y) = de(i);
                    px(&pixels, CHECK_ICONO, x as f32, y as f32)
                        .iter()
                        .any(|&c| c > 40)
                })
                .collect();
            hay.iter().map(|&i| i as f32 + 0.5).sum::<f32>() / hay.len() as f32
        };
        let medio = lado / 2;
        assert!(tinta_en(0.0, &|x| (x, medio)) > centro + 1.0);
        assert!(tinta_en(1.0, &|y| (medio, y)) > centro + 1.0);
        // A medio camino, de lado.
        let (ancho, alto) = caja(0.5);
        assert!(
            ancho > 0 && alto > 0 && ancho.abs_diff(alto) <= 1,
            "a medias: {ancho}×{alto}"
        );
        // En el tablero gira con el bloque: en `LENTO`, de cerrada a abierta, pasando por en medio.
        let card = con_agentes();
        let tablero = llave(&card);
        let mut app = en_alta(card.clone());
        // Se comparan en placas del mismo alto: el grabado de detrás crece con ella.
        let qr = |app: &App| flecha_de(app, "Pagos con QR");
        let caja = |app: &App| flecha_de(app, "Corte de caja");
        let cerrada = qr(&app);
        let mut ya = en_alta(card);
        de_golpe(
            &mut ya,
            [Message::AbrirPlanDelTablero(tablero.clone(), QR.into())],
        );
        let abierta = qr(&ya);
        assert_ne!(cerrada, abierta);
        let _ = app.update(Message::AbrirPlanDelTablero(tablero, QR.into()));
        let t0 = app.now;
        assert_eq!(qr(&app), cerrada);
        let _ = app.update(Message::Frame(t0 + LENTO / 2));
        let medio = qr(&app);
        assert!(medio != cerrada && medio != abierta);
        let _ = app.update(Message::Frame(t0 + LENTO));
        assert_eq!(qr(&app), abierta);
        // La de los otros planes no se mueve.
        assert_eq!(caja(&app), caja(&ya));
    }

    /// `c` como lo guarda un px.
    fn px_de(c: Color) -> [u8; 3] {
        let [r, g, b, _] = c.into_rgba8();
        [r, g, b]
    }

    /// El color de un px.
    fn color_de([r, g, b]: [u8; 3]) -> Color {
        Color::from_rgb8(r, g, b)
    }

    /// Donde no hay letra en el renglón del plan cuyo nombre está en `p`: abajo a su izquierda.
    fn hueco_de(p: Point) -> Point {
        Point::new(p.x - 30.0, p.y + FILA_H / 2.0 - 2.0)
    }

    #[test]
    fn the_plan_row_answers_the_mouse() {
        let app = en_alta(con_agentes());
        let p = donde(&dice(&app), "Pagos con QR").center();
        let impresora = donde(&dice(&app), "Impresora").center();
        let (hueco, otro) = (hueco_de(p), hueco_de(impresora));
        let (c, fuera) = (mouse::Cursor::Available(p), mouse::Cursor::Unavailable);
        let ms = std::time::Duration::from_millis;
        let mut v = Viva::de(app.view(), ALTA);
        let en =
            |v: &mut Viva<'_>, c: mouse::Cursor, p: Point| px(&v.pixeles(c), ALTA.width, p.x, p.y);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        let antes = en(&mut v, fuera, hueco);
        let encima = look::sobre(look::tinta(), FONDO_ENCIMA, color_de(antes));
        // Encima del que abre un bloque: entre los dos a la mitad de `MEDIO`, y en `MEDIO`, tinta al 6 %.
        v.raton(mouse::Event::CursorMoved { position: p }, c);
        v.cuadro(t0, c);
        v.cuadro(t0 + ms(90), c);
        let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        let medio = suma(en(&mut v, c, hueco));
        assert!(
            suma(antes) < medio && medio < suma(px_de(encima)),
            "{medio}"
        );
        v.cuadro(t0 + MEDIO, c);
        let lit = en(&mut v, c, hueco);
        assert!(is(lit, encima), "{lit:?}");
        assert_eq!(tocable_mano(&v, c), mouse::Interaction::Pointer);
        // Apretado, al 16 % en `RAPIDO`; soltarlo abre su bloque.
        let t1 = t0 + ms(400);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), c);
        v.cuadro(t1, c);
        v.cuadro(t1 + RAPIDO, c);
        let hundido = en(&mut v, c, hueco);
        assert!(
            is(
                hundido,
                look::sobre(look::tinta(), FONDO_PRESION, color_de(antes))
            ),
            "{hundido:?}"
        );
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), c);
        assert!(
            matches!(&v.mensajes[..], [Message::AbrirPlanDelTablero(_, plan)] if plan == QR),
            "{:?}",
            v.mensajes
        );
        // Uno sin agentes queda como hoy: no se enciende ni pone la mano, y el otro se apaga.
        let c = mouse::Cursor::Available(impresora);
        let sin = en(&mut v, fuera, otro);
        let t2 = t1 + ms(1000);
        v.raton(
            mouse::Event::CursorMoved {
                position: impresora,
            },
            c,
        );
        v.cuadro(t2, c);
        v.cuadro(t2 + MEDIO, c);
        assert_eq!(en(&mut v, c, otro), sin);
        assert_eq!(en(&mut v, c, hueco), antes);
        assert_ne!(tocable_mano(&v, c), mouse::Interaction::Pointer);
    }

    #[test]
    fn reduced_motion_moves_nothing() {
        let card = con_agentes();
        let tablero = llave(&card);
        let mut app = en_alta(card);
        app.reducir = true;
        let cerrado = app.tarjeta_rect().unwrap().h;
        let bloque = bloque_de_qr(&app, &con_agentes().plans[0], 0.0);
        // El bloque, entero al instante.
        let _ = app.update(Message::AbrirPlanDelTablero(tablero.clone(), QR.into()));
        assert!((app.tarjeta_rect().unwrap().h - (cerrado + bloque)).abs() < 0.01);
        assert!(hay(&dice(&app), "Aprobado, con dos detalles."));
        assert!(!app.moving());
        // El hilo, igual.
        let _ = app.update(Message::AbrirHilo(QR.into()));
        assert_eq!(app.abierto(QR).hilo, 1.0);
        assert!(!app.moving());
        // Y el fondo de un renglón: encima, al 6 % en el primer cuadro; apretado, al 16 %.
        {
            let p = donde(&dice(&app), "Pagos con QR").center();
            let (hueco, c) = (hueco_de(p), mouse::Cursor::Available(p));
            let mut v = Viva::de(app.view(), ALTA);
            let en = |v: &mut Viva<'_>| px(&v.pixeles(c), ALTA.width, hueco.x, hueco.y);
            let t0 = std::time::Instant::now();
            v.cuadro(t0, mouse::Cursor::Unavailable);
            let antes = color_de(en(&mut v));
            v.raton(mouse::Event::CursorMoved { position: p }, c);
            v.cuadro(t0, c);
            let lit = en(&mut v);
            assert!(
                is(lit, look::sobre(look::tinta(), FONDO_ENCIMA, antes)),
                "{lit:?}"
            );
            v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), c);
            v.cuadro(t0, c);
            let hundido = en(&mut v);
            assert!(
                is(hundido, look::sobre(look::tinta(), FONDO_PRESION, antes)),
                "{hundido:?}"
            );
        }
        // Lo que hace un agente cambia sin entrar.
        let mut otra = con_agentes();
        otra.plans[0].agents[0].doing = "lee el resultado: 1980 pasan".into();
        llega(&mut app, 100, Some(otra));
        assert_eq!(app.agentes_mov.entra("a1", app.now), 1.0);
        assert!(!app.moving());
        // Y se cierra de golpe.
        let _ = app.update(Message::AbrirPlanDelTablero(tablero, QR.into()));
        assert_eq!(app.tarjeta_rect().unwrap().h, cerrado);
        assert!(!app.moving());
    }

    #[test]
    fn a_plan_without_agents_still_goes_to_its_agent() {
        let mut app = mesa(3, ALTA);
        let mut card = con_agentes();
        card.plans[2].agent = Some(app.pane_ref(102));
        card.plans[0].agent = Some(app.pane_ref(101));
        llega(&mut app, 100, Some(card));
        // Responde como el que tiene agentes: encima, en `MEDIO`, la tinta al 6 %, y la mano.
        {
            let p = donde(&dice(&app), "Impresora").center();
            let (hueco, c) = (hueco_de(p), mouse::Cursor::Available(p));
            let fuera = mouse::Cursor::Unavailable;
            let mut v = Viva::de(app.view(), ALTA);
            let en = |v: &mut Viva<'_>, c| px(&v.pixeles(c), ALTA.width, hueco.x, hueco.y);
            let t0 = std::time::Instant::now();
            v.cuadro(t0, fuera);
            let antes = color_de(en(&mut v, fuera));
            v.raton(mouse::Event::CursorMoved { position: p }, c);
            v.cuadro(t0, c);
            v.cuadro(t0 + MEDIO, c);
            let lit = en(&mut v, c);
            let encima = look::sobre(look::tinta(), FONDO_ENCIMA, antes);
            assert!(is(lit, encima), "{lit:?}");
            assert_eq!(tocable_mano(&v, c), mouse::Interaction::Pointer);
        }
        clic(&mut app, "Impresora");
        assert_eq!(app.active, 2);
        // Uno con agentes los abre, aunque tenga su panel.
        let _ = app.update(Message::SelectTab(0));
        clic(&mut app, "Pagos con QR");
        assert_eq!(app.active, 0);
        assert!(hay(&dice(&app), "corre cargo test --workspace"));
    }

    #[test]
    fn a_click_on_a_session_goes_to_its_tab() {
        let mut app = mesa(3, ALTA);
        let mut card = con_agentes();
        let sesion = PlanAgent {
            id: "s9".into(),
            kind: AgentKind::Session,
            role: "sesión".into(),
            pane: Some(app.pane_ref(102)),
            ..trabaja("s9", "sesión", 4, "lee el plan")
        };
        card.plans[0].agents.push(sesion);
        llega(&mut app, 100, Some(card));
        clic(&mut app, "Pagos con QR");
        clic(&mut app, "sesión");
        assert_eq!(app.active, 2);
    }

    /// El valor del renglón del plan `plan`, a la derecha.
    fn valor_de(app: &App, plan: &str) -> String {
        let t = dice(app);
        let y = donde(&t, plan).center_y();
        let valor = t.iter().rfind(|(_, r)| (r.center_y() - y).abs() < 2.0);
        valor.unwrap().0.clone()
    }

    #[test]
    fn a_quiet_agent_rings_its_plan() {
        let mut card = con_agentes();
        card.plans[1].agents[0].last = AHORA - 6 * 60;
        let app = con(card.clone());
        assert_eq!(valor_de(&app, "Corte de caja"), "quieto · 6/9");
        // Su punto es un anillo ámbar: la orilla en ámbar y el centro, el fondo.
        let r = donde(&dice(&app), "Corte de caja");
        let pixels = render(app.view(), app.window);
        let at = |x: f32| px(&pixels, app.window.width, x, r.center_y());
        assert!(cerca(at(r.x - 15.0), ALZADO), "{:?}", at(r.x - 15.0));
        assert!(cerca(at(r.x - 17.5), AMBER), "{:?}", at(r.x - 17.5));
        // Los textos no cambian de color.
        for texto in ["Corte de caja", "quieto · 6/9"] {
            assert!(!en_ambar(&app, texto), "{texto}");
        }
        assert_eq!(al_pie(&app), "Corte de caja: construye lleva 6 min quieto.");
        // El de al lado sigue en óxido.
        assert!(cerca(punto_de(&app, "Pagos con QR"), RUST));
        // Si además espera algo, el ámbar lleno gana.
        card.plans[1].stuck = espera(BlockedKind::Permission, 6);
        let app = con(card.clone());
        assert!(cerca(punto_de(&app, "Corte de caja"), AMBER));
        assert!(!hay(&dice(&app), "quieto · 6/9"));
        // Uno que terminó no está quieto.
        card.plans[1].stuck = None;
        card.plans[1].agents[0].finished = Some(AHORA - 6 * 60);
        let app = con(card);
        assert_eq!(valor_de(&app, "Corte de caja"), "T7 · 6/9");
        assert_eq!(al_pie(&app), "Nada te espera.");
    }

    #[test]
    fn waiting_wins_the_summary() {
        let mut card = con_agentes();
        card.plans[1].agents[0].last = AHORA - 6 * 60;
        card.plans[0].stuck = espera(BlockedKind::Permission, 6);
        let app = con(card.clone());
        assert_eq!(al_pie(&app), "Pagos con QR te espera hace 6 min.");
        // Después de lo que espera, el contexto y el relevo; el quieto, antes de quien tomó el mando.
        let mut app = mesa(1, VENTANA);
        let mut dice = |card: &TaishoCard, es: &str, en: &str| {
            for (lang, esperado) in [("es", es), ("en", en)] {
                app.lang = lang;
                assert_eq!(app.ultima(100, card, true), esperado);
            }
        };
        card.plans[0].stuck = None;
        card.ctx = Some(0.86);
        dice(&card, "Preparando el relevo.", "Preparing the handoff.");
        card.relief = Some(Relief {
            choices: Vec::new(),
            chosen: Some(String::new()),
        });
        dice(
            &card,
            "Esperando al agente nuevo.",
            "Waiting for the new agent.",
        );
        (card.ctx, card.relief, card.taken) = (Some(0.04), None, Some(AHORA - 60));
        dice(
            &card,
            "Corte de caja: construye lleva 6 min quieto.",
            "Corte de caja: construye has been idle for 6 min.",
        );
        // Con varios, cuántos.
        card.plans[0].agents[1].last = AHORA - 9 * 60;
        dice(
            &card,
            "2 agentes llevan rato quietos.",
            "2 agents have been idle for a while.",
        );
        // Un nombre largo se corta para que quepa lo demás.
        card.plans[0].agents[1].last = AHORA;
        card.plans[1].name = "Corte de caja ".repeat(8);
        app.lang = "es";
        let ultima = app.ultima(100, &card, true);
        assert!(
            ultima.ends_with("…: construye lleva 6 min quieto."),
            "{ultima}"
        );
        let advance = app.ui_advance * VALOR / UI_SIZE;
        assert!(text_width(cells(&ultima), advance) <= ROOM, "{ultima}");
    }

    /// Los textos que se ven en la ventana: los de un `scrollable`, donde quedan tras desplazarse y sin los que tapa su
    /// orilla.
    #[derive(Default)]
    struct Vistos {
        textos: Vec<(String, Rectangle)>,
        /// El `scrollable` al que se va a entrar y en el que se está: lo que se ve de él y cuánto se desplazó.
        siguiente: Option<(Rectangle, Vector)>,
        dentro: Option<(Rectangle, Vector)>,
    }

    impl Operation for Vistos {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            let antes = self.dentro;
            if let Some(s) = self.siguiente.take() {
                self.dentro = Some(s);
            }
            operate(self);
            self.dentro = antes;
        }

        fn scrollable(
            &mut self,
            _: Option<&Id>,
            bounds: Rectangle,
            _: Rectangle,
            desplazado: Vector,
            _: &mut dyn operation::Scrollable,
        ) {
            self.siguiente = Some((bounds, desplazado));
        }

        fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
            if crate::icons::tests::es_icono(text) {
                return;
            }
            let r = match self.dentro {
                Some((ventana, desplazado)) => {
                    let r = Rectangle::new(bounds.position() - desplazado, bounds.size());
                    if !ventana.intersects(&r) {
                        return;
                    }
                    r
                }
                None => bounds,
            };
            self.textos.push((text.to_owned(), r));
        }
    }

    /// Lo que se ve tras una rueda de `dy` px hacia abajo con el mouse en `p`.
    fn tras_la_rueda(app: &App, p: Point, dy: f32) -> Vec<(String, Rectangle)> {
        let renderer = headless();
        let mut e = app.view();
        let mut tree = Tree::new(e.as_widget());
        let limites = Limits::new(Size::ZERO, app.window);
        let node = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
        let mut mandados = Vec::new();
        let rueda = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -dy },
        };
        e.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(rueda),
            Layout::new(&node),
            mouse::Cursor::Available(p),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut mandados),
            &Rectangle::with_size(app.window),
        );
        let mut vistos = Vistos::default();
        e.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut vistos);
        vistos.textos
    }

    #[test]
    fn a_tall_board_scrolls_inside() {
        let mut card = con_agentes();
        let qr = &mut card.plans[0];
        qr.agents = (1..=6)
            .map(|n| trabaja(&format!("a{n}"), &format!("agente {n}"), n, "lee el código"))
            .collect();
        qr.thread = (1..=4)
            .map(|n| ThreadMsg {
                id: format!("s1:{n}"),
                at: AHORA - (5 - n) * 60,
                way: Way::ToAgent,
                who: format!("agente {n}"),
                text: format!("Mensaje {n}: haz la tarea {n}."),
            })
            .collect();
        let mut app = mesa(1, Size::new(1200.0, 500.0));
        llega(&mut app, 100, Some(card.clone()));
        let sin_abrir = app.tarjeta_rect().unwrap().h;
        let _ = app.update(Message::AbrirPlanDelTablero(llave(&card), QR.into()));
        let _ = app.update(Message::AbrirHilo(QR.into()));
        asentar(&mut app);
        // Cabe en lo que deja la ventana, y la placa se dibuja de ese alto.
        let placa = app.tarjeta_rect().unwrap();
        assert!(placa.h > sin_abrir);
        assert!(placa.h <= app.libre().height, "{placa:?}");
        let pixels = render(app.view(), app.window);
        let x = placa.x + 5.0;
        assert!(cerca(
            px(&pixels, app.window.width, x, placa.y + placa.h - 3.0),
            ALZADO
        ));
        assert!(!cerca(
            px(&pixels, app.window.width, x, placa.y + placa.h + 2.0),
            ALZADO
        ));
        // La cabeza y la última línea, a la vista y en su lugar.
        let antes = tras_la_rueda(&app, Point::ORIGIN, 0.0);
        let dentro = |t: &[(String, Rectangle)], s: &str| {
            let r = donde(t, s);
            r.y >= placa.y && r.y + r.height <= placa.y + placa.h
        };
        assert!(dentro(&antes, "kiosko-api"));
        assert!(dentro(&antes, "Nada te espera."));
        assert!(dentro(&antes, "agente 1"));
        // Los de más abajo, tapados.
        assert!(!hay(&antes, "Mensaje 4: haz la tarea 4."), "{antes:?}");
        // La rueda sobre los planes los mueve, y no la cabeza ni la última línea.
        let sobre = donde(&antes, "agente 1").center();
        let despues = tras_la_rueda(&app, sobre, 120.0);
        let y = |t: &[(String, Rectangle)], s: &str| donde(t, s).y;
        for fijo in ["kiosko-api", "contexto", "Nada te espera."] {
            assert_eq!(y(&antes, fijo), y(&despues, fijo), "{fijo}");
        }
        assert!((y(&antes, "agente 3") - y(&despues, "agente 3") - 120.0).abs() < 0.5);
        assert!(!hay(&despues, "Pagos con QR"));
        // Hasta el fondo: el último mensaje y el último plan.
        let fondo = tras_la_rueda(&app, sobre, 2000.0);
        assert!(hay(&fondo, "Mensaje 4: haz la tarea 4.") && hay(&fondo, "Impresora"));
        assert_eq!(y(&antes, "kiosko-api"), y(&fondo, "kiosko-api"));
        // Sobre la cabeza no se mueve nada.
        let cabeza = donde(&antes, "kiosko-api").center();
        assert_eq!(tras_la_rueda(&app, cabeza, 120.0), antes);
    }

    #[test]
    fn state_of_a_gone_plan_is_forgotten() {
        let mut app = con(con_agentes());
        let tablero = llave(&con_agentes());
        // La tarjeta de un plan con su hilo abierto: lo suyo no es del tablero.
        let mut suelto = plan_7();
        suelto.thread = vec![ThreadMsg {
            id: "s7:1".into(),
            ..ThreadMsg::default()
        }];
        plan::llega(&mut app, 100, Some(suelto.clone()));
        for m in [
            Message::AbrirPlanDelTablero(tablero.clone(), QR.into()),
            Message::AbrirHilo(QR.into()),
            Message::AbrirMensaje("s1:1".into()),
            Message::VerSubagente(QR.into(), "a1".into()),
            Message::AbrirHilo(suelto.id.clone()),
            Message::AbrirMensaje("s7:1".into()),
        ] {
            let _ = app.update(m);
        }
        let abierto = |app: &App| {
            (
                app.plan_abierto.get(&tablero).cloned(),
                app.hilos_abiertos.contains(QR),
                app.mensajes_abiertos.contains("s1:1"),
                app.sub_abierto.is_some(),
            )
        };
        let suyo = |app: &App| {
            app.hilos_abiertos.contains(&suelto.id) && app.mensajes_abiertos.contains("s7:1")
        };
        assert_eq!(abierto(&app), (Some(QR.into()), true, true, true));
        // Con lo mismo, nada cambia.
        llega(&mut app, 100, Some(con_agentes()));
        assert_eq!(abierto(&app), (Some(QR.into()), true, true, true));
        // Se va el mensaje y luego el subagente: solo ellos.
        let mut card = con_agentes();
        card.plans[0].thread.clear();
        llega(&mut app, 100, Some(card.clone()));
        assert_eq!(abierto(&app), (Some(QR.into()), true, false, true));
        card.plans[0].agents.remove(0);
        llega(&mut app, 100, Some(card.clone()));
        assert_eq!(abierto(&app), (Some(QR.into()), true, false, false));
        // Se va el plan: todo lo suyo. Si vuelve, vuelve cerrado.
        card.plans.remove(0);
        llega(&mut app, 100, Some(card));
        assert_eq!(abierto(&app), (None, false, false, false));
        llega(&mut app, 100, Some(con_agentes()));
        assert_eq!(abierto(&app), (None, false, false, false));
        assert!(!hay(&dice(&app), "corre cargo test --workspace"));
        // Se va el tablero: su plan abierto también.
        let _ = app.update(Message::AbrirPlanDelTablero(tablero.clone(), CAJA.into()));
        llega(&mut app, 100, None);
        assert!(app.plan_abierto.is_empty());
        // Y lo de la tarjeta del plan se quedó.
        assert!(suyo(&app));
    }

    #[test]
    fn an_open_plan_left_without_agents_is_forgotten() {
        let mut app = con(con_agentes());
        let tablero = llave(&con_agentes());
        let _ = app.update(Message::AbrirPlanDelTablero(tablero, QR.into()));
        let mut card = con_agentes();
        (card.plans[0].agents, card.plans[0].thread) = (Vec::new(), Vec::new());
        llega(&mut app, 100, Some(card));
        assert!(app.plan_abierto.is_empty());
        // Si vuelven, vuelve cerrado.
        llega(&mut app, 100, Some(con_agentes()));
        assert!(!hay(&dice(&app), "corre cargo test --workspace"));
    }

    #[test]
    fn each_plan_says_what_it_does() {
        let alta = Size::new(1200.0, 700.0);
        let en = |card: TaishoCard| {
            let mut app = mesa(1, alta);
            llega(&mut app, 100, Some(card));
            app
        };
        let app = en(con_detalles());
        let t = dice(&app);
        let textos: Vec<_> = t.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            textos[8..],
            [
                "Pagos con QR",
                "3/6",
                "Construye: Leer el código",
                "12 min",
                "Sigue: Cobrar sin conexión",
                "Hecha: La pantalla del QR",
                "48 min",
                "Corte de caja",
                "6/9",
                "¿El corte lleva las propinas?",
                "Sigue: El cierre del día",
                "Hecha: Contar el efectivo",
                "25 min",
                "Impresora",
                "8/8",
                "Terminó",
                "hace 40 min",
                // La pregunta ya se lee arriba.
                "Corte de caja te espera.",
            ]
        );
        assert!(en_ambar(&app, "¿El corte lleva las propinas?"));
        assert!(!en_ambar(&app, "Construye: Leer el código"));
        // Alineado bajo el nombre, y todo dentro del tablero.
        let x = |s: &str| donde(&t, s).x;
        assert!((x("Construye: Leer el código") - x("Pagos con QR")).abs() < 1.0);
        let ultima = donde(&t, "Corte de caja te espera.");
        let r = app.tarjeta_rect().unwrap();
        assert!((r.y + r.h - ultima.y - ultima.height - 15.0).abs() < 1.0);
        // Con un permiso, dice qué pide, desde cuándo y en qué estaba.
        let mut card = con_detalles();
        card.plans[1].stuck = espera(BlockedKind::Permission, 6);
        card.plans[1].stage = Some(Stage::Fixing);
        let app = en(card.clone());
        let t = dice(&app);
        assert!(hay(&t, "Te pide un permiso") && hay(&t, "Corrige: Las propinas"));
        assert!(en_ambar(&app, "Te pide un permiso"));
        // Una pregunta larga va entera, en dos renglones.
        let larga = "¿El corte lleva las propinas de la noche pasadas o solo las del turno?";
        card.plans[1].stuck = nota(larga);
        let entera = |app: &App| {
            let t = dice(app);
            t.windows(2)
                .any(|w| format!("{} {}", w[0].0, w[1].0) == larga)
        };
        assert!(entera(&en(card.clone())));
        // En cualquier ventana sale entera, o la última línea dice lo que cabe de ella.
        for alto in (365..700).step_by(5) {
            let mut app = mesa(1, Size::new(1200.0, alto as f32));
            llega(&mut app, 100, Some(card.clone()));
            let t = dice(&app);
            let ultima = &t.last().unwrap().0;
            assert_ne!(
                entera(&app),
                ultima.starts_with("¿El corte"),
                "{alto}: {t:?}"
            );
        }
        // La de un plan que no se ve la dice la última línea.
        let mut muchos = card.clone();
        muchos.plans = (1..=7)
            .map(|n| un_plan(&format!("plan {n}"), 1, 2, None))
            .collect();
        muchos.plans[0] = card.plans[0].clone();
        muchos.plans[6].stuck = nota("¿A o B?");
        assert_eq!(dice(&en(muchos)).last().unwrap().0, "¿A o B?");
        // Sin nota, cuál es; y una tarea sin título, su número.
        card.plans[1].stuck = nota(" ");
        card.plans[0].current.as_mut().unwrap().title.clear();
        card.plans[0].next = Some(String::new());
        let t = dice(&en(card));
        assert!(hay(&t, "Detenida: Las propinas") && hay(&t, "Construye: T4"));
        assert!(!t.iter().any(|(s, _)| s == "Sigue: "), "{t:?}");
    }

    #[test]
    fn a_low_window_says_less_of_each_plan() {
        let ve = |alto: f32| {
            let mut app = mesa(1, Size::new(1200.0, alto));
            llega(&mut app, 100, Some(con_detalles()));
            let r = app.tarjeta_rect()?;
            assert!(r.y + r.h <= alto - crate::chrome::FOOT - 10.0, "{alto}");
            let t = dice(&app);
            Some(
                [
                    "Hecha: La pantalla del QR",
                    "Sigue: Cobrar sin conexión",
                    "Construye: Leer el código",
                    "T4 · 3/6",
                ]
                .map(|s| hay(&t, s)),
            )
        };
        assert_eq!(ve(700.0), Some([true, true, true, false]));
        assert_eq!(ve(490.0), Some([false, true, true, false]));
        assert_eq!(ve(450.0), Some([false, true, true, false]));
        assert_eq!(ve(420.0), Some([false, false, true, false]));
        // Donde no cabe nada de eso, como antes.
        assert_eq!(ve(370.0), Some([false, false, false, true]));
        assert_eq!(ve(350.0), None);
        // Mientras se elige a quién darle el mando, los planes solo llevan su nombre.
        let mut card = con_detalles();
        card.relief = el_relevo().relief;
        let mut app = mesa(1, Size::new(1200.0, 900.0));
        llega(&mut app, 100, Some(card));
        assert!(hay(&dice(&app), "T4 · 3/6"));
    }

    #[test]
    fn each_plan_says_where_it_is() {
        let fila = |plan: TaishoPlan| {
            let mut card = al_mando();
            card.plans = vec![plan];
            // Tan baja que cada plan solo lleva su renglón.
            let mut app = mesa(1, Size::new(1200.0, 300.0));
            llega(&mut app, 100, Some(card));
            let t = dice(&app);
            let y = donde(&t, "Uno").center_y();
            let valor = t.iter().rfind(|(_, r)| (r.center_y() - y).abs() < 2.0);
            (valor.unwrap().0.clone(), punto_de(&app, "Uno"), app)
        };
        let parado = |stuck| TaishoPlan {
            stuck,
            ..un_plan("Uno", 3, 6, Some(4))
        };
        for (kind, que) in [
            (BlockedKind::Permission, "permiso · 3/6"),
            (BlockedKind::Question, "respuesta · 3/6"),
            (BlockedKind::Auth, "sesión · 3/6"),
        ] {
            let (valor, punto, _) = fila(parado(espera(kind, 6)));
            assert_eq!(valor, que);
            assert!(cerca(punto, AMBER), "{kind:?}");
        }
        // Una nota no dice qué falta: se queda el número de su tarea, en ámbar.
        let (valor, punto, _) = fila(parado(nota("¿A o B?")));
        assert_eq!(valor, "T4 · 3/6");
        assert!(cerca(punto, AMBER));
        // Entre dos tareas, solo cuántas van. Y con uno solo, «1 plan».
        let (valor, punto, app) = fila(un_plan("Uno", 3, 6, None));
        assert_eq!(valor, "3/6");
        assert!(cerca(punto, RUST));
        assert!(hay(&textos(&app), "1 plan · empezó hace 2 h"));
        // El que terminó y espera algo sigue esperando.
        let (valor, ..) = fila(TaishoPlan {
            stuck: espera(BlockedKind::Permission, 6),
            ..un_plan("Uno", 6, 6, None)
        });
        assert_eq!(valor, "permiso · 6/6");
    }

    #[test]
    fn the_board_replaces_the_plan_card() {
        let capas = |app: &App| Tree::new(app.view().as_widget()).children.len();
        let mut app = mesa(1, VENTANA);
        let solo = capas(&app);
        plan::llega(&mut app, 100, Some(plan_7()));
        assert!(app.plan_view().is_some());
        llega(&mut app, 100, Some(al_mando()));
        let ve = |app: &App| {
            (
                app.taisho_view().is_some(),
                app.plan_a_la_vista().is_some(),
                app.plan_en_la_barra().is_some(),
                hay(&textos(app), "GitHub, nativo"),
            )
        };
        assert_eq!(ve(&app), (true, false, false, false));
        assert_eq!(capas(&app), solo);
        // Escondido o cerrado, el plan tampoco sale.
        for signo in ["–", "×"] {
            let mut app = mesa(1, VENTANA);
            plan::llega(&mut app, 100, Some(plan_7()));
            llega(&mut app, 100, Some(al_mando()));
            clic(&mut app, signo);
            assert_eq!(ve(&app), (false, false, false, false), "{signo}");
            assert_eq!(capas(&app), solo, "{signo}");
        }
        // Sin tablero, vuelve.
        llega(&mut app, 100, None);
        assert_eq!(ve(&app), (false, true, false, true));
        // En una pestaña partida, el tablero gana aunque el foco esté en el panel del plan.
        app.tabs[0].root.split(100, crate::layout::Dir::Right, 7);
        llega(&mut app, 7, Some(al_mando()));
        assert_eq!(ve(&app), (true, false, false, false));
        // Y entre dos tableros, el del panel con foco.
        let mut otro = al_mando();
        otro.title = "otro".into();
        llega(&mut app, 100, Some(otro));
        assert_eq!(app.taisho_a_la_vista().unwrap().title, "otro");
    }

    #[test]
    fn a_board_lives_as_long_as_its_pane_and_its_plugin() {
        let mut app = mesa(2, VENTANA);
        for pane in [100, 101] {
            llega(&mut app, pane, Some(al_mando()));
        }
        app.pane_closed(101);
        assert_eq!(app.taishos.keys().collect::<Vec<_>>(), [&100]);
        app.plugin_off("otro", "otro se apagó".into());
        assert_eq!(app.taishos.len(), 1);
        app.plugin_off("agentes", "agentes se apagó".into());
        assert!(app.taishos.is_empty());
    }

    #[test]
    fn the_last_line_says_what_waits() {
        let mut app = mesa(1, VENTANA);
        let mut dice = |card: &TaishoCard, es: &str, en: &str| {
            for (lang, esperado) in [("es", es), ("en", en)] {
                app.lang = lang;
                assert_eq!(app.ultima(100, card, true), esperado);
            }
        };
        let permiso = |min| espera(BlockedKind::Permission, min);
        let mut card = al_mando();
        dice(
            &card,
            "Corte de caja te espera hace 6 min.",
            "Corte de caja has been waiting for 6 min.",
        );
        // Recién llegado.
        card.plans[1].stuck = permiso(0);
        dice(
            &card,
            "Corte de caja te espera.",
            "Corte de caja is waiting for you.",
        );
        // Con otras, la que lleva más.
        card.plans[0].stuck = permiso(2);
        card.plans[1].stuck = permiso(6);
        dice(
            &card,
            "Corte de caja y 1 más te esperan.",
            "Corte de caja and 1 more are waiting for you.",
        );
        // Una nota cuenta desde el último cambio de su plan.
        card.plans[2].stuck = nota("¿A o B?");
        card.plans[2].updated = AHORA - 7 * 60;
        dice(
            &card,
            "Impresora y 2 más te esperan.",
            "Impresora and 2 more are waiting for you.",
        );
        card.plans[2].updated = AHORA - 5 * 60;
        dice(
            &card,
            "Corte de caja y 2 más te esperan.",
            "Corte de caja and 2 more are waiting for you.",
        );
        // Sola, dice la nota, en un renglón; vacía, que espera.
        (card.plans[0].stuck, card.plans[1].stuck) = (None, None);
        card.plans[2].stuck = nota("¿A\no B?");
        dice(&card, "¿A o B?", "¿A o B?");
        card.plans[2].stuck = nota(" ");
        dice(
            &card,
            "Impresora te espera.",
            "Impresora is waiting for you.",
        );
        // Lo que te espera va antes que el relevo.
        card.ctx = Some(0.86);
        dice(
            &card,
            "Impresora te espera.",
            "Impresora is waiting for you.",
        );
        card.plans[2].stuck = None;
        card.taken = Some(AHORA - 60);
        dice(&card, "Preparando el relevo.", "Preparing the handoff.");
        let relevo = |chosen: Option<&str>| {
            Some(Relief {
                choices: vec![Choice {
                    id: "s-2".into(),
                    name: "pruebas".into(),
                    free: 0.88,
                    busy: false,
                }],
                chosen: chosen.map(Into::into),
            })
        };
        card.relief = relevo(Some("pruebas"));
        dice(&card, "Esperando a pruebas.", "Waiting for pruebas.");
        card.relief = relevo(Some(""));
        dice(
            &card,
            "Esperando al agente nuevo.",
            "Waiting for the new agent.",
        );
        // Mientras se ofrece, la lista va en su lugar y la pregunta la dice la pastilla.
        card.relief = relevo(None);
        dice(&card, "¿A quién le paso el mando?", "Who takes command?");
        // Sin relevo, los primeros 10 minutos.
        (card.ctx, card.relief) = (Some(0.04), None);
        dice(
            &card,
            "Tomó el mando hace 1 min.",
            "Took command 1 min ago.",
        );
        card.taken = Some(AHORA - 59);
        dice(&card, "Tomó el mando ahora.", "Took command just now.");
        card.taken = Some(AHORA - 599);
        dice(
            &card,
            "Tomó el mando hace 9 min.",
            "Took command 9 min ago.",
        );
        for taken in [Some(AHORA - 600), None] {
            card.taken = taken;
            dice(&card, "Nada te espera.", "Nothing is waiting for you.");
        }
    }

    #[test]
    fn the_new_agent_is_chosen_at_first() {
        let app = con(el_relevo());
        let t = dice(&app);
        let textos: Vec<_> = t.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            textos[6..],
            [
                "contexto",
                "queda 14 %",
                "Pagos con QR",
                "T6 · 5/6",
                "Corte de caja",
                "T8 · 7/9",
                "Impresora",
                "listo · 8/8",
                "¿A quién le paso el mando?",
                "Agente nuevo",
                "100 % libre",
                "claude · pruebas",
                "88 % libre",
                "claude · docs",
                "62 % libre",
                "claude · qr",
                "trabajando",
                "Pasar el mando",
            ]
        );
        assert_eq!(elegido(&app), "Agente nuevo");
        // Su punto, lleno; el de otro, hueco; el ocupado, sin él.
        assert!(cerca(punto_de(&app, "Agente nuevo"), INK));
        assert!(cerca(punto_de(&app, "claude · docs"), ALZADO));
        let pixels = render(app.view(), VENTANA);
        let contorno = |nombre: &str| {
            let r = donde(&t, nombre);
            let en = |dx| px(&pixels, VENTANA.width, r.x - 15.0 + dx, r.center_y());
            (-4..=4).any(|dx| en(dx as f32)[0] > 50)
        };
        assert!(contorno("claude · docs") && !contorno("claude · qr"));
        // El botón, en hueso, y los 435 de alto del boceto.
        let r = donde(&t, "Pasar el mando");
        assert!(cerca(
            px(&pixels, VENTANA.width, r.x - 20.0, r.center_y()),
            INK
        ));
        let x = VENTANA.width - W - 22.0 + 5.0;
        let dentro = |y: f32| cerca(px(&pixels, VENTANA.width, x, y), ALZADO);
        assert!(dentro(54.0 + 432.0) && !dentro(54.0 + 436.0));
        // En inglés, y sin nadie más abierto.
        let mut card = el_relevo();
        card.relief.as_mut().unwrap().choices.remove(0);
        let mut app = con(card);
        app.lang = "en";
        let t = dice(&app);
        for texto in [
            "Who takes command?",
            "New agent",
            "100% free",
            "62% free",
            "working",
            "Hand over command",
        ] {
            assert!(hay(&t, texto), "{texto}: {t:?}");
        }
        let mut card = el_relevo();
        card.relief.as_mut().unwrap().choices.clear();
        assert_eq!(elegido(&con(card)), "Agente nuevo");
    }

    #[test]
    fn only_three_agents_are_offered() {
        let mut card = el_relevo();
        let choices = &mut card.relief.as_mut().unwrap().choices;
        choices.insert(2, agente("s-caja", "claude · caja", 0.5));
        let mut app = con(card);
        let t = dice(&app);
        assert!(hay(&t, "claude · caja") && !hay(&t, "claude · qr"));
        // A uno que no se ve no se le puede elegir.
        let id = al_mando().id;
        let _ = app.update(Message::RelevoElegir(id, "s-qr".into()));
        assert_eq!(elegido(&app), "Agente nuevo");
    }

    #[test]
    fn a_busy_agent_cannot_be_chosen() {
        let mut app = con(el_relevo());
        clic(&mut app, "claude · docs");
        assert_eq!(elegido(&app), "claude · docs");
        // El clic en el ocupado no hace nada, y tampoco llega a la terminal.
        let p = donde(&textos(&app), "claude · qr").center();
        let (mensajes, status) = widgets_click(&mut app, p, VENTANA);
        assert!(mensajes.is_empty(), "{mensajes:?}");
        assert_eq!(status, iced::event::Status::Captured);
        let _ = app.update(Message::RelevoElegir(el_relevo().id, "s-qr".into()));
        assert_eq!(elegido(&app), "claude · docs");
        clic(&mut app, "Agente nuevo");
        assert_eq!(elegido(&app), "Agente nuevo");
    }

    #[test]
    fn a_candidate_lights_and_the_chosen_one_stays() {
        let app = con(el_relevo());
        let t = dice(&app);
        let (docs, nuevo) = (donde(&t, "claude · docs"), donde(&t, "Agente nuevo"));
        // A 3 px de la orilla de cada renglón, antes de su marca (como `elegido`), y el centro del punto del elegido.
        let x = VENTANA.width - W - 22.0 + 1.0 + 6.0 + 3.0;
        let (hueco, del_elegido) = (
            Point::new(x, docs.center_y()),
            Point::new(x, nuevo.center_y()),
        );
        let punto = Point::new(nuevo.x - 15.0, nuevo.center_y());
        let fuera = mouse::Cursor::Unavailable;
        let ms = std::time::Duration::from_millis;
        let mut v = Viva::de(app.view(), VENTANA);
        let en = |v: &mut Viva<'_>, c: mouse::Cursor, p: Point| {
            px(&v.pixeles(c), VENTANA.width, p.x, p.y)
        };
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        let antes = en(&mut v, fuera, hueco);
        let su_punto = en(&mut v, fuera, punto);
        assert!(cerca(en(&mut v, fuera, del_elegido), NEGRO));
        assert!(is(su_punto, INK), "{su_punto:?}");
        // Encima de uno sin elegir: en `MEDIO`, la tinta al 6 % sobre lo que había, y la mano.
        let c = mouse::Cursor::Available(docs.center());
        v.raton(
            mouse::Event::CursorMoved {
                position: docs.center(),
            },
            c,
        );
        v.cuadro(t0, c);
        v.cuadro(t0 + MEDIO, c);
        let lit = en(&mut v, c, hueco);
        let encima = look::sobre(look::tinta(), FONDO_ENCIMA, color_de(antes));
        assert!(is(lit, encima), "{lit:?}");
        assert_eq!(tocable_mano(&v, c), mouse::Interaction::Pointer);
        // Encima del elegido: se queda en el negro de la terminal, con su punto, y también pone la mano.
        let c = mouse::Cursor::Available(nuevo.center());
        v.raton(
            mouse::Event::CursorMoved {
                position: nuevo.center(),
            },
            c,
        );
        let t1 = t0 + ms(500);
        v.cuadro(t1, c);
        v.cuadro(t1 + MEDIO, c);
        let quieto = en(&mut v, c, del_elegido);
        assert!(cerca(quieto, NEGRO), "{quieto:?}");
        assert_eq!(en(&mut v, c, punto), su_punto);
        assert_eq!(en(&mut v, c, hueco), antes);
        assert_eq!(tocable_mano(&v, c), mouse::Interaction::Pointer);
        // Presionados, los dos encogen como un renglón (`ENCOGE_RENGLON`): son de ancho completo, y con `ENCOGE` su
        // orilla se correría más allá de los 3 px donde se mira. La fila es el tablero sin su borde de 1 px ni
        // `RELEVO_X`.
        let fila_w = W - 2.0 - 2.0 * RELEVO_X;
        assert!(fila_w * (1.0 - ENCOGE) / 2.0 > 4.0);
        assert!(fila_w * (1.0 - ENCOGE_RENGLON) / 2.0 < 2.0);
        let t2 = t0 + ms(1000);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), c);
        v.cuadro(t2, c);
        v.cuadro(t2 + RAPIDO, c);
        let hundido = en(&mut v, c, del_elegido);
        assert!(cerca(hundido, NEGRO), "{hundido:?}");
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), c);
        let c = mouse::Cursor::Available(docs.center());
        v.raton(
            mouse::Event::CursorMoved {
                position: docs.center(),
            },
            c,
        );
        let t3 = t2 + ms(500);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), c);
        v.cuadro(t3, c);
        v.cuadro(t3 + RAPIDO, c);
        let hundido = en(&mut v, c, hueco);
        let presion = look::sobre(look::tinta(), FONDO_PRESION, color_de(antes));
        assert!(is(hundido, presion), "{hundido:?} contra {presion:?}");
    }

    #[test]
    fn a_choice_that_left_falls_back_to_new() {
        let mut sin = el_relevo();
        sin.relief.as_mut().unwrap().choices.remove(1);
        let mut ocupado = el_relevo();
        ocupado.relief.as_mut().unwrap().choices[1].busy = true;
        // Otra oferta del mismo mando empieza de cero.
        let mut otra = el_relevo();
        otra.relief = None;
        for (que, card) in [("se fue", sin), ("ocupado", ocupado), ("sin oferta", otra)] {
            let mut app = con(el_relevo());
            clic(&mut app, "claude · docs");
            // Si llega otra vez con él libre, sigue elegido.
            llega(&mut app, 100, Some(el_relevo()));
            assert_eq!(elegido(&app), "claude · docs", "{que}");
            let ofrece = card.relief.is_some();
            llega(&mut app, 100, Some(card));
            if ofrece {
                assert_eq!(elegido(&app), "Agente nuevo", "{que}");
            }
            // Al volver no se elige solo: la persona ya pudo haber leído «Agente nuevo».
            llega(&mut app, 100, Some(el_relevo()));
            assert_eq!(elegido(&app), "Agente nuevo", "{que}");
            clic(&mut app, "Pasar el mando");
            assert_eq!(
                recibio(&app, "agentes"),
                ["relevo:2026-12-12-kiosko:nuevo"],
                "{que}"
            );
        }
    }

    #[test]
    fn a_choice_goes_away_with_its_board() {
        type SeVa = (&'static str, fn(&mut App));
        let se_van: [SeVa; 4] = [
            ("sin tarjeta", |app| llega(app, 101, None)),
            ("el plugin se apagó", |app| {
                app.plugin_off("agentes", "agentes se apagó".into());
            }),
            ("otro mando en su panel", |app| {
                llega(app, 101, Some(al_mando_de("otro")));
            }),
            ("el panel se cerró", |app| app.pane_closed(101)),
        ];
        for (que, se_va) in se_van {
            let mut app = mesa(2, VENTANA);
            let _ = app.update(Message::SelectTab(1));
            llega(&mut app, 101, Some(el_relevo()));
            clic(&mut app, "claude · docs");
            // El de otro panel que se va no lo toca.
            llega(&mut app, 100, Some(al_mando_de("ajeno")));
            llega(&mut app, 100, None);
            assert_eq!(elegido(&app), "claude · docs", "{que}");
            se_va(&mut app);
            assert!(app.relevo_elegido.is_empty(), "{que}");
            llega(&mut app, 101, Some(el_relevo()));
            assert_eq!(elegido(&app), "Agente nuevo", "{que}");
        }
    }

    #[test]
    fn passing_the_command_is_the_primary_button() {
        let app = con(el_relevo());
        let r = donde(&dice(&app), "Pasar el mando");
        // Dentro del botón, fuera de su letra.
        let p = Point::new(r.x - 20.0, r.center_y());
        let encima = mouse::Cursor::Available(p);
        let en = |pixels: &[u8]| px(pixels, VENTANA.width, p.x, p.y);
        let mut v = Viva::de(app.view(), VENTANA);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, mouse::Cursor::Unavailable);
        assert!(is(
            en(&v.pixeles(mouse::Cursor::Unavailable)),
            look::tinta()
        ));
        // Encima y asentado, lo lleno pasa a lo claro.
        v.raton(mouse::Event::CursorMoved { position: p }, encima);
        v.cuadro(t0 + std::time::Duration::from_millis(10), encima);
        v.cuadro(t0 + std::time::Duration::from_millis(400), encima);
        let lit = en(&v.pixeles(encima));
        assert!(is(lit, look::claro()), "{lit:?}");
        // Apretar y soltar pasa el mando de su tablero.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        let id = el_relevo().id;
        let pasa: Vec<_> = v
            .mensajes
            .iter()
            .filter(|m| matches!(m, Message::PasarElMando(_)))
            .collect();
        assert!(
            matches!(pasa.as_slice(), [Message::PasarElMando(de)] if *de == id),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn passing_the_command_tells_the_plugin() {
        let mut app = con(el_relevo());
        // Otro plugin tiene su tablero en la misma pestaña.
        app.tabs[0].root.split(100, crate::layout::Dir::Right, 7);
        let (pane, mut suyo) = (app.pane_ref(7), el_relevo());
        suyo.id = "otro".into();
        let card = Some(Box::new(suyo));
        let llega_otro = FromPlugin::TaishoCard { pane, card };
        let _ = app.update(Message::Plugin("otro".into(), llega_otro));
        let antes = app.plugins.sent.borrow().len();
        clic(&mut app, "Pasar el mando");
        // Un clic, un mensaje, y solo al suyo.
        let nuevo = "relevo:2026-12-12-kiosko:nuevo";
        assert_eq!(recibio(&app, "agentes"), [nuevo]);
        assert_eq!(app.plugins.sent.borrow().len(), antes + 1);
        assert!(recibio(&app, "otro").is_empty());
        // Si el plugin no hizo caso, el botón sigue vivo, y manda lo que esté elegido.
        clic(&mut app, "claude · pruebas");
        clic(&mut app, "Pasar el mando");
        let pruebas = "relevo:2026-12-12-kiosko:s-pruebas";
        assert_eq!(recibio(&app, "agentes"), [nuevo, pruebas]);
        // Con alguien elegido, la lista se va y vuelve la última línea. Un clic que llega tarde no manda nada.
        let mut card = el_relevo();
        card.relief.as_mut().unwrap().chosen = Some("claude · pruebas".into());
        llega(&mut app, 100, Some(card));
        let t = dice(&app);
        assert!(hay(&t, "Esperando a claude · pruebas."));
        assert!(!hay(&t, "Pasar el mando") && !hay(&t, "Agente nuevo"));
        let _ = app.update(Message::PasarElMando(el_relevo().id));
        assert_eq!(recibio(&app, "agentes").len(), 2);
    }

    #[test]
    fn the_list_shows_fewer_plans_before_leaving() {
        let mut card = el_relevo();
        card.plans = (1..=8)
            .map(|n| un_plan(&format!("plan {n}"), 1, 2, None))
            .collect();
        for n in [3, 7] {
            card.plans[n].stuck = espera(BlockedKind::Permission, 6);
        }
        // Lo que mide el resto de la ventana, y el tablero sin sus planes.
        let sin = 54.0 + crate::chrome::FOOT + 10.0 + 435.0 - 3.0 * 32.0;
        let ve = |card: &TaishoCard, alto: f32| {
            let mut app = mesa(1, Size::new(1200.0, alto));
            llega(&mut app, 100, Some(card.clone()));
            if app.taisho_view().is_none() {
                assert!(app.taisho_en_la_barra().is_some(), "{alto}");
                return None;
            }
            let t = dice(&app);
            let (ultimo, r) = t.last().unwrap();
            assert!(r.y + r.height < alto - crate::chrome::FOOT - 10.0);
            assert_eq!(ultimo == "Pasar el mando", card.relief.is_some());
            // Sin la última línea, que nombra a uno.
            let t = &t[..t.len() - 1];
            let de_planes = |s: &&String| s.starts_with("plan ") || s.starts_with("y ");
            let planes: Vec<String> = t
                .iter()
                .map(|(s, _)| s)
                .filter(de_planes)
                .cloned()
                .collect();
            Some(planes.join(", "))
        };
        let con = |renglones: f32| ve(&card, sin + renglones * 32.0);
        // Los que esperan son los últimos en esconderse, aunque vayan al final y haya lugar: ninguna línea dice quién
        // espera. Todos guardan su orden.
        let seis = "plan 1, plan 2, plan 3, plan 4, plan 5, plan 8, y 2 más";
        assert_eq!(con(9.0).as_deref(), Some(seis));
        assert_eq!(con(7.0).as_deref(), Some(seis));
        let cinco = "plan 1, plan 2, plan 3, plan 4, plan 8, y 3 más";
        assert_eq!(con(6.0).as_deref(), Some(cinco));
        let tres = "plan 1, plan 4, plan 8, y 5 más";
        assert_eq!(con(4.0).as_deref(), Some(tres));
        assert_eq!(con(3.0).as_deref(), Some("plan 4, plan 8, y 6 más"));
        assert_eq!(con(2.0).as_deref(), Some("plan 4, y 7 más"));
        assert_eq!(con(1.0).as_deref(), Some("y 8 más"));
        assert_eq!(con(0.9), None);
        // Sin la lista, los seis primeros, y no se encoge: el que no cabe va a la barra.
        let seis = "plan 1, plan 2, plan 3, plan 4, plan 5, plan 6, y 2 más";
        let mut sin_lista = card.clone();
        sin_lista.relief = None;
        assert_eq!(ve(&sin_lista, 488.0), None);
        assert_eq!(ve(&sin_lista, 490.0).as_deref(), Some(seis));
    }

    #[test]
    fn the_pill_stands_for_the_board() {
        let mut app = con(al_mando());
        plan::llega(&mut app, 100, Some(plan_7()));
        assert!(!barra(&app).contains(&"将".to_owned()));
        clic(&mut app, "–");
        // Una sola: la del plan no sale.
        let t = barra(&app);
        assert!(t.contains(&"3 planes · 17/23".to_owned()), "{t:?}");
        assert!(t.contains(&"将".to_owned()) && !t.contains(&"計".to_owned()));
        // Con el mouse encima, la última línea del tablero.
        let (_, asoma) = app.pie().taisho.unwrap();
        assert_eq!(asoma, "Corte de caja te espera hace 6 min.");
        clic(&mut app, "3 planes · 17/23");
        assert!(app.taisho_view().is_some());
        assert!(!barra(&app).contains(&"将".to_owned()));
        // Mientras ofrece el mando, lo que espera es la respuesta.
        let mut card = el_relevo();
        llega(&mut app, 100, Some(card.clone()));
        clic(&mut app, "–");
        assert!(barra(&app).contains(&"queda 14 %".to_owned()));
        let asoma = |app: &App| app.pie().taisho.unwrap().1;
        assert_eq!(asoma(&app), "¿A quién le paso el mando?");
        card.plans[1].stuck = espera(BlockedKind::Permission, 6);
        llega(&mut app, 100, Some(card));
        assert_eq!(asoma(&app), "Corte de caja te espera hace 6 min.");
        // Cerrado y sin oferta, ni la pastilla, ni la del plan.
        llega(&mut app, 100, Some(al_mando()));
        let _ = app.update(Message::VistaDePlan(llave(&al_mando()), Vista::Cerrada));
        let t = barra(&app);
        assert!(!t.contains(&"将".to_owned()) && !t.contains(&"計".to_owned()));
    }

    #[test]
    fn an_offer_shows_the_pill_of_a_closed_board() {
        let ve = |app: &App| (app.taisho_view().is_some(), app.pie().taisho.is_some());
        let mut sin_prisa = el_relevo();
        sin_prisa.ctx = Some(0.42);
        // Con poco contexto o con mucho: basta la oferta.
        for (ofrece, dice) in [(el_relevo(), "queda 14 %"), (sin_prisa, "3 planes · 20/23")] {
            let mut app = con(al_mando());
            clic(&mut app, "×");
            assert_eq!(ve(&app), (false, false));
            llega(&mut app, 100, Some(ofrece.clone()));
            assert_eq!(ve(&app), (false, true), "sigue cerrado");
            let t = textos(&app);
            let r = donde(&t, dice);
            let pixels = render(app.view(), VENTANA);
            // Su punto, que va antes del kanji.
            let x = donde(&t, "将").x - 8.0 - 3.5;
            assert!(cerca(px(&pixels, VENTANA.width, x, r.center_y()), AMBER));
            // Contestada o retirada, la pastilla se va y el tablero sigue cerrado.
            let mut contestada = ofrece.clone();
            contestada.relief.as_mut().unwrap().chosen = Some(String::new());
            let mut retirada = ofrece.clone();
            retirada.relief = None;
            for card in [contestada, retirada] {
                llega(&mut app, 100, Some(card));
                assert_eq!(ve(&app), (false, false));
                llega(&mut app, 100, Some(ofrece.clone()));
                assert_eq!(ve(&app), (false, true));
            }
            clic(&mut app, dice);
            assert_eq!(ve(&app), (true, false));
            assert!(hay(&textos(&app), "Pasar el mando"));
        }
    }

    #[test]
    fn the_shortcut_hides_and_brings_the_board() {
        let mut app = con(al_mando());
        plan::llega(&mut app, 100, Some(plan_7()));
        let ve = |app: &App| {
            (
                app.taisho_view().is_some(),
                app.taisho_en_la_barra().is_some(),
            )
        };
        for esperado in [(false, true), (true, false), (false, true)] {
            let _ = app.action(Action::Plan);
            assert_eq!(ve(&app), esperado);
        }
        // Al plan de la misma pestaña, que no se ve, no lo toca.
        assert_eq!(app.vista_de_plan(&plan_7().id), Vista::Completa);
        // Trae el cerrado, y cierra la capa que lo taparía.
        let cerrado = Message::VistaDePlan(llave(&al_mando()), Vista::Cerrada);
        let _ = app.update(cerrado);
        assert_eq!(ve(&app), (false, false));
        app.layers.open(Layer::Palette, app.now);
        let _ = app.action(Action::Plan);
        assert_eq!((ve(&app), app.layers.top()), ((true, false), None));
        // Sin lugar no se esconde: al agrandar la ventana, vuelve.
        let resized = |size| Message::Window(iced::window::Event::Resized(size));
        let _ = app.update(resized(Size::new(1200.0, 200.0)));
        assert_eq!(ve(&app), (false, true));
        let _ = app.action(Action::Plan);
        let _ = app.update(resized(VENTANA));
        assert_eq!(ve(&app), (true, false));
        // Sin tablero, es la del plan otra vez.
        llega(&mut app, 100, None);
        let _ = app.action(Action::Plan);
        assert_eq!(app.vista_de_plan(&plan_7().id), Vista::Pastilla);
    }

    #[test]
    fn the_taisho_waits_like_one_more() {
        let mut app = mesa(1, VENTANA);
        let mut ultima = |card: &TaishoCard, es: &str, en: &str| {
            for (lang, esperado) in [("es", es), ("en", en)] {
                app.lang = lang;
                assert_eq!(app.ultima(100, card, true), esperado);
            }
        };
        let permiso = |min| espera(BlockedKind::Permission, min);
        let mut card = el_mando_paso();
        card.stuck = permiso(6);
        ultima(
            &card,
            "El taisho te espera hace 6 min.",
            "The taisho has been waiting for 6 min.",
        );
        card.stuck = permiso(0);
        ultima(
            &card,
            "El taisho te espera.",
            "The taisho is waiting for you.",
        );
        // Con un plan de otro agente, el que lleva más.
        card.stuck = permiso(6);
        card.plans[1].stuck = permiso(2);
        ultima(
            &card,
            "El taisho y 1 más te esperan.",
            "The taisho and 1 more are waiting for you.",
        );
        card.plans[1].stuck = permiso(7);
        ultima(
            &card,
            "Corte de caja y 1 más te esperan.",
            "Corte de caja and 1 more are waiting for you.",
        );
        // Sus planes no cambian de color.
        card.plans[1].stuck = None;
        let app = con(card);
        for plan in ["Pagos con QR", "Corte de caja"] {
            assert!(cerca(punto_de(&app, plan), RUST), "{plan}");
        }
        assert!(hay(&dice(&app), "El taisho te espera hace 6 min."));
    }

    #[test]
    fn a_board_without_plans_says_so() {
        let mut card = al_mando();
        card.plans.clear();
        let app = con(card);
        let t: Vec<_> = dice(&app).into_iter().map(|(s, _)| s).collect();
        assert_eq!(
            t,
            [
                "–",
                "×",
                "将 · TAISHO",
                "kiosko-api",
                "0/0",
                "0 planes · empezó hace 2 h",
                "contexto",
                "queda 58 %",
                "Nada te espera.",
            ]
        );
        // Los 259 del boceto sin sus tres renglones de 32.
        let pixels = render(app.view(), VENTANA);
        let x = VENTANA.width - W - 22.0 + 5.0;
        let dentro = |y: f32| cerca(px(&pixels, VENTANA.width, x, y), ALZADO);
        assert!(dentro(54.0 + 160.0) && !dentro(54.0 + 164.0));
    }

    #[test]
    fn what_came_back_waiting_does_not_invent_since_when() {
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
        let mut app = mesa(2, VENTANA);
        let volvio = crate::salir::AlVolver::de(&info, 2400).unwrap();
        app.al_volver.insert(101, volvio);
        let mut card = al_mando();
        card.plans[1].agent = Some(app.pane_ref(101));
        assert_eq!(app.ultima(100, &card, true), "Corte de caja te espera.");
        // Si ya espera otra cosa, o es otro agente, esa hora sí se sabe.
        let hace = "Corte de caja te espera hace 6 min.";
        card.plans[1].stuck = espera(BlockedKind::Question, 6);
        assert_eq!(app.ultima(100, &card, true), hace);
        card.plans[1].stuck = espera(BlockedKind::Permission, 6);
        card.plans[1].agent = Some(app.pane_ref(100));
        assert_eq!(app.ultima(100, &card, true), hace);
        // Lo mismo el taisho, por el panel donde va su tablero.
        card.plans[1].stuck = None;
        card.stuck = espera(BlockedKind::Permission, 6);
        assert_eq!(app.ultima(101, &card, true), "El taisho te espera.");
        let hace = "El taisho te espera hace 6 min.";
        assert_eq!(app.ultima(100, &card, true), hace);
        card.stuck = espera(BlockedKind::Question, 6);
        assert_eq!(app.ultima(101, &card, true), hace);
        // Y así lo dice el tablero de ese panel.
        card.stuck = espera(BlockedKind::Permission, 6);
        llega(&mut app, 101, Some(card));
        let _ = app.update(Message::SelectTab(1));
        assert!(hay(&dice(&app), "El taisho te espera."));
    }

    #[test]
    fn more_than_six_plans_are_counted() {
        let mut card = al_mando();
        card.plans = (1..=8)
            .map(|n| un_plan(&format!("plan {n}"), 1, 2, None))
            .collect();
        let ve = |card: &TaishoCard| {
            let t = dice(&con(card.clone()));
            let vistos = (1..=8).filter(|n| hay(&t, &format!("plan {n}"))).count();
            let mas = t.iter().find(|(s, _)| s.starts_with("y "));
            (vistos, mas.map(|(s, _)| s.clone()), t)
        };
        let (vistos, mas, t) = ve(&card);
        assert_eq!((vistos, mas.as_deref()), (6, Some("y 2 más")));
        assert!(donde(&t, "y 2 más").y > donde(&t, "plan 6").y);
        // La cuenta es de todos, también de los que no se ven.
        assert!(hay(&t, "8/16") && hay(&t, "8 planes · empezó hace 2 h"));
        // La última línea queda dentro, con sus 14 px y el borde.
        let ultima = donde(&t, "Nada te espera.");
        let abajo = 54.0 + alto(7.0 * FILA_H, None);
        assert!(
            (abajo - ultima.y - ultima.height - 15.0).abs() < 1.0,
            "{ultima:?}"
        );
        card.plans.truncate(6);
        let (vistos, mas, _) = ve(&card);
        assert_eq!((vistos, mas), (6, None));
    }

    #[test]
    fn a_plan_without_notices_says_so() {
        let mut app = mesa(2, VENTANA);
        let mut card = al_mando();
        card.plans.push(un_plan("recibos", 0, 0, None));
        card.plans[0].agent = Some(app.pane_ref(101));
        llega(&mut app, 100, Some(card));
        let t = dice(&app);
        let y = donde(&t, "recibos").center_y();
        assert!((donde(&t, "sin avisos").center_y() - y).abs() < 2.0);
        // No corre, que se sepa, y no suma a la cuenta.
        assert!(!cerca(punto_de(&app, "recibos"), RUST));
        assert!(hay(&t, "17/23"));
        clic(&mut app, "recibos");
        assert_eq!(app.active, 0);
        clic(&mut app, "Pagos con QR");
        assert_eq!(app.active, 1, "el que tiene agente sí lleva a él");
    }

    #[test]
    fn low_context_is_amber() {
        let ve = |ctx: Option<f32>| {
            let mut card = al_mando();
            card.ctx = ctx;
            let app = con(card);
            let t = dice(&app);
            let rotulo = donde(&t, "contexto");
            let y = rotulo.center_y();
            let (queda, r) = t
                .iter()
                .rfind(|(_, r)| (r.center_y() - y).abs() < 2.0)
                .unwrap()
                .clone();
            // Los colores de la raya, entre los dos textos.
            let pixels = render(app.view(), VENTANA);
            let raya = (rotulo.x + rotulo.width) as u32 + 4..r.x as u32 - 4;
            let hay = |c: Color| {
                raya.clone()
                    .any(|x| cerca(px(&pixels, VENTANA.width, x as f32, y), c))
            };
            // Los dos textos van como la raya.
            for texto in ["contexto", &queda] {
                assert_eq!(en_ambar(&app, texto), hay(AMBER), "{texto}");
            }
            (queda, hay(AMBER), hay(RUST))
        };
        assert_eq!(ve(Some(0.79)), ("queda 21 %".into(), false, true));
        assert_eq!(ve(Some(0.80)), ("queda 20 %".into(), true, false));
        // Como se lee: lo que dice «queda 20 %» ya es poco.
        assert_eq!(ve(Some(0.796)), ("queda 20 %".into(), true, false));
        assert_eq!(ve(Some(1.4)), ("queda 0 %".into(), true, false));
        assert_eq!(ve(None), ("—".into(), false, false));
    }

    #[test]
    fn long_texts_are_cut_inside_the_board() {
        let largo = "Un nombre larguísimo que no cabe de ninguna manera en el tablero";
        let mut card = al_mando();
        card.title = largo.into();
        card.plans[0].name = largo.into();
        card.plans[1].name = format!("Dos\nrenglones {largo}");
        let mira = |card: &TaishoCard| {
            let t = dice(&con(card.clone()));
            for (s, r) in &t {
                assert!(!s.contains('\n'), "{s:?}");
                // El «×» mide más que su signo.
                let der = VENTANA.width - 22.0 - if s == "×" { 0.0 } else { 16.0 };
                assert!(r.x + r.width <= der, "«{s}» se sale: {r:?}");
            }
            let cortados = t.iter().filter(|(s, _)| s.contains('…')).count();
            (cortados, t.last().unwrap().0.clone())
        };
        // El nombre se corta, pero lo que dice de él se queda.
        let (cortados, ultima) = mira(&card);
        assert_eq!(cortados, 4);
        assert!(ultima.starts_with("Dos renglones") && ultima.ends_with("… te espera hace 6 min."));
        card.plans[1].stuck = nota(&"palabra ".repeat(25));
        let (_, ultima) = mira(&card);
        assert!(ultima.starts_with("Dos renglones") && ultima.ends_with("… te espera."));
        // Lo que dice cada plan bajo su nombre, también.
        let mut con_todo = con_detalles();
        let qr = &mut con_todo.plans[0];
        qr.current.as_mut().unwrap().title = largo.into();
        qr.next = Some(largo.into());
        qr.last.as_mut().unwrap().title = largo.into();
        assert_eq!(mira(&con_todo).0, 3);
        // Los de la lista del relevo, también: el libre, el elegido y el ocupado.
        card.relief = el_relevo().relief;
        for choice in &mut card.relief.as_mut().unwrap().choices {
            choice.name = format!("Dos\nrenglones {largo}");
        }
        let (cortados, _) = mira(&card);
        assert_eq!(cortados, 6);
    }

    #[test]
    fn the_board_reads_in_every_theme() {
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            for (que, color) in [
                ("un plan", look::tinta()),
                ("en qué va", look::suave()),
                ("lo que espera", look::ambar()),
                ("los que faltan y los ocupados", look::apagado()),
            ] {
                let k = contraste(color, look::alzado());
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
            for (que, color, fondo) in [
                ("el elegido", look::tinta(), look::terminal(1.0)),
                ("lo que tiene libre", look::suave(), look::terminal(1.0)),
                ("el botón", look::negro(), look::tinta()),
                ("el botón bajo el mouse", look::negro(), look::claro()),
            ] {
                let k = contraste(color, fondo);
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
        }
    }

    #[test]
    fn a_click_never_reaches_what_is_below() {
        let mut app = con(al_mando());
        // Dos paneles, uno sobre otro, con su divisor bajo el tablero.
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
            (app.drag.is_some(), app.sobre_el_plan())
        };
        // A 5 px de la orilla izquierda: ahí no llega la tarjeta del plan, que es más angosta.
        let izq = VENTANA.width - W - 22.0;
        assert_eq!(aprieta(&mut app, izq + 5.0), (false, true));
        assert_eq!(aprieta(&mut app, izq - 5.0), (true, false));
        // Ni a la terminal.
        let p = Point::new(izq + 5.0, 100.0);
        let (_, status) = widgets_click(&mut app, p, VENTANA);
        assert_eq!(status, iced::event::Status::Captured);
        let fuera = Point::new(izq - 5.0, 100.0);
        let (_, status) = widgets_click(&mut app, fuera, VENTANA);
        assert_eq!(status, iced::event::Status::Ignored);
        // Y cierra la capa abierta, como un clic en un panel.
        let mut app = con(al_mando());
        app.layers.open(Layer::Palette, app.now);
        clic(&mut app, "kiosko-api");
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn a_board_that_does_not_fit_goes_to_the_bar() {
        let ve = |app: &App| {
            (
                app.taisho_view().is_some(),
                app.taisho_en_la_barra().is_some(),
            )
        };
        for (w, h, cabe) in [
            (1200.0, 560.0, true),
            (1200.0, 300.0, false),
            (400.0, 560.0, false),
        ] {
            let mut app = mesa(1, Size::new(w, h));
            assert_eq!(ve(&app), (false, false));
            llega(&mut app, 100, Some(al_mando()));
            assert_eq!(ve(&app), (cabe, !cabe), "{w} × {h}");
        }
        // Escondido, también; cerrado, ni ahí, aunque llegue otra vez.
        let mut app = con(al_mando());
        clic(&mut app, "–");
        assert_eq!(ve(&app), (false, true));
        let mut app = con(al_mando());
        clic(&mut app, "×");
        llega(&mut app, 100, Some(el_mando_paso()));
        assert_eq!(ve(&app), (false, false));
    }

    #[test]
    fn the_shadow_does_not_darken_the_bar() {
        // Con la lista, el tablero llega casi a la barra y su sombra cae en ella.
        let mut app = con(el_relevo());
        let pie = VENTANA.height - crate::chrome::FOOT;
        let reloj = textos(&app).into_iter().find(|(_, r)| r.y > pie);
        let (_, r) = reloj.expect("el reloj");
        let hora_de = |app: &App| {
            let pixels = render(app.view(), VENTANA);
            (r.y as u32..(r.y + r.height) as u32)
                .flat_map(|y| (r.x as u32..(r.x + r.width) as u32).map(move |x| (x, y)))
                .map(|(x, y)| px(&pixels, VENTANA.width, x as f32, y as f32))
                .collect::<Vec<_>>()
        };
        let con_tablero = hora_de(&app);
        let _ = app.update(Message::VistaDePlan(llave(&el_relevo()), Vista::Cerrada));
        assert!(app.taisho_view().is_none());
        assert_eq!(con_tablero, hora_de(&app));
    }

    #[test]
    fn the_board_never_moves_the_layers() {
        // El campo de la paleta con el foco, y el tablero que llega, toma el lugar del plan y se va debajo.
        let mut app = mesa(1, VENTANA);
        app.layers.open(Layer::Palette, app.now);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, PALETTE));
        llega(&mut app, 100, Some(al_mando()));
        assert!(app.taisho_view().is_some());
        assert!(ui.focused(&app, PALETTE));
        plan::llega(&mut app, 100, Some(plan_7()));
        assert!(ui.focused(&app, PALETTE));
        llega(&mut app, 100, None);
        assert!(app.plan_view().is_some());
        assert!(ui.focused(&app, PALETTE));
        plan::llega(&mut app, 100, None);
        assert!(ui.focused(&app, PALETTE));
    }

    /// Guarda la orilla derecha de la ventana en PNG en la ruta de `TSUBA_TAISHO_PNG`, a 2x, para compararla a ojo con
    /// el boceto: `TSUBA_TAISHO_PNG=tablero.png cargo test -p tsuba paints_the_board -- --ignored`. `TSUBA_TAISHO_CASO`
    /// elige cuál: `al-mando`, el de fábrica, `detalles`, `paso`, `relevo`, `pastilla`,
    /// `pastilla-poco`, `pastilla-espera` y, del boceto `tablero-agentes.html`, `agentes` o `quieto`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_board() {
        const ZOOM: u32 = 2;
        crate::caras::tests::ghost_font_installed();
        let out = std::env::var("TSUBA_TAISHO_PNG").expect("falta TSUBA_TAISHO_PNG");
        let caso = std::env::var("TSUBA_TAISHO_CASO").unwrap_or_default();
        // Con el alto de su ventana en el boceto.
        let (mut card, alto) = match caso.as_str() {
            "paso" => (el_mando_paso(), 400.0),
            "relevo" => (el_relevo(), 560.0),
            "detalles" => (con_detalles(), 600.0),
            "pastilla" => (al_mando(), 180.0),
            "pastilla-espera" => (al_mando(), 180.0),
            "pastilla-poco" => (el_relevo(), 180.0),
            "agentes" => (con_agentes(), 620.0),
            "quieto" => {
                let mut card = con_agentes();
                let caja = &mut card.plans[1].agents[0];
                (caja.last, caja.stalled) = (AHORA - 6 * 60, "espera cargo test".into());
                (card, 560.0)
            }
            _ => (al_mando(), 400.0),
        };
        let ventana = Size::new(1200.0, alto);
        let mut app = mesa(1, ventana);
        if caso == "pastilla" {
            // En el boceto va en óxido: nada espera.
            card.plans[1].stuck = None;
        }
        let abre = match caso.as_str() {
            "agentes" => Some(QR),
            "quieto" => Some(CAJA),
            _ => None,
        };
        if let Some(plan) = abre {
            let _ = app.update(Message::AbrirPlanDelTablero(llave(&card), plan.into()));
        }
        llega(&mut app, 100, Some(card));
        // El agente de la barra, como en el boceto.
        let fields = vec![tsuba_plugin::Field::Event {
            state: Some(RunState::Working),
            text: "Trabajando".into(),
            time: String::new(),
            button: "agent-panel".into(),
            agent: "claude".into(),
            since: None,
            kind: BlockedKind::None,
        }];
        let pane = app.pane_ref(100);
        let status = FromPlugin::Status { pane, fields };
        let _ = app.update(Message::Plugin("agentes".into(), status));
        let vista = app.view();
        let mut tree = Tree::new(vista.as_widget());
        let pixels = render_a(ZOOM, &Theme::Dark, &mut tree, vista, ventana);
        // La orilla derecha, con el tablero.
        let (w, h) = (440 * ZOOM, ventana.height as u32 * ZOOM);
        let ancho = ventana.width as u32 * ZOOM;
        let orilla: Vec<u8> = pixels
            .chunks_exact(ancho as usize * 4)
            .flat_map(|fila| &fila[(ancho - w) as usize * 4..])
            .copied()
            .collect();
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &orilla, w, h, color).unwrap();
    }
}
