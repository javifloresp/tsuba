//! Quién trabaja en cada plan y qué se dicen: las sesiones y los subagentes que cuentan los hooks (dentro.rs), atados a
//! los planes del avance, con sus tokens.
//!
//! **A qué plan va cada uno** (`atar`). Un subagente va al plan de su etiqueta (`plan: <id> · tarea: <n>` en su
//! encargo); sin etiqueta, al único plan vivo que dirige su sesión, y si dirige varios, a ninguno: no se adivina. Una
//! sesión va a los planes que dirige.
//!
//! **Los tokens**, leídos de su transcript: la sesión desde que Tsuba la vio (`Sesion::inicio`) y cada subagente desde el
//! principio del suyo. Cada línea se cuenta con la regla del consumo (`consumo::tokens_de_linea`: sin lo leído del
//! caché, un `message.id` una vez, `<synthetic>` no). Solo se leen los transcripts de los agentes atados a un plan.
//!
//! **Cómo se lee.** Un transcript puede ser grande y seguir creciendo: de cada uno se guarda hasta dónde se leyó, y
//! cada vez se lee solo lo nuevo, a lo más `MAX_LECTURA` bytes por archivo y `MAX_VUELTA` entre todos; lo que falte, en
//! la siguiente vuelta. Se cuenta hasta el último `\n`: un renglón a medias espera a que se cierre. Uno de más de
//! `MAX_LECTURA` no cabe en una lectura y se salta entero. Un archivo más corto que lo leído es otro y se vuelve a leer
//! desde el principio. Solo se abre un archivo regular: un FIFO congelaría el hilo.
//!
//! El transcript de un subagente es la `agent_transcript_path` de su `SubagentStop`. Antes de eso, la ruta que da
//! Claude Code junto al de su sesión: `<transcript sin .jsonl>/subagents/agent-<id>.jsonl`, o una subcarpeta de
//! `subagents`, que es donde los busca el consumo.
//!
//! **Cuándo terminó un subagente.** Con su `SubagentStop` (dentro.rs) o, de respaldo, con el `finished` de su
//! `meta.json`: `true` lo cierra aunque el Stop no llegara, y `null` lo deja abierto aunque haya llegado uno de una vuelta
//! anterior.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tsuba_plugin::{
    AgentKind, MAX_MSG, PlanAgent, PlanCard, QUIETO, TaishoCard, ThreadMsg, Way, encode,
};

use crate::avance::{Plan, corre, epoca};
use crate::consumo::{DEPTH, tokens_de_linea, walk};
use crate::dentro::{Hace, MAX_ARG, MAX_DETALLE, Sesion, Subagente, Verbo, cortar, meta};
use crate::estado::Panes;
use crate::idioma::t;
use crate::lineas::{Relaunches, file_name};
use crate::transcripcion::one_line;

/// Lo más que se lee de un transcript en una vuelta.
pub const MAX_LECTURA: u64 = 4 << 20;
/// Lo más que se lee de todos los transcripts en una vuelta.
pub const MAX_VUELTA: u64 = 8 << 20;
/// Lo que se ve un subagente que terminó, en segundos.
pub const LISTO_VIDA: u64 = 30 * 60;
/// Los agentes de un plan que se mandan: primero los que trabajan.
pub const MAX_AGENTES: usize = 6;
/// Los mensajes de un plan que se mandan, los últimos.
pub const HILO_TARJETA: usize = 12;
/// Lo más que mide la línea de una tarjeta (`recortar_tablero`, `recortar_plan`).
pub const TOPE_TARJETA: usize = 256 << 10;
/// A lo que se cortan el encargo y el informe si la tarjeta no cabe.
const CORTO: usize = 256;
/// Lo que mide la línea alrededor de la tarjeta (`{"t":"taisho_card","pane":…,"card":…}`), con un panel largo.
const SOBRE: usize = 256;

/// Lo leído de cada transcript: hasta dónde, los ids vistos y la cuenta.
pub struct Fichas {
    fichas: BTreeMap<PathBuf, Ficha>,
    /// Lo más que se lee de un archivo en una vuelta.
    tope: u64,
    /// Lo más que se lee entre todos en una vuelta.
    vuelta: u64,
}

#[derive(Default)]
struct Ficha {
    /// Lo leído: justo después de un `\n`, o dentro del renglón que se salta.
    hasta: u64,
    /// Se salta un renglón de más del tope: lo que sigue hasta su `\n` no cuenta.
    saltando: bool,
    vistos: HashSet<String>,
    tokens: u64,
}

impl Fichas {
    pub fn new() -> Fichas {
        Fichas {
            fichas: BTreeMap::new(),
            tope: MAX_LECTURA,
            vuelta: MAX_VUELTA,
        }
    }

    #[cfg(test)]
    fn con_tope(tope: u64) -> Fichas {
        Fichas {
            tope,
            ..Fichas::new()
        }
    }

    /// `leer_hasta` con el tope de un archivo.
    #[cfg(test)]
    fn leer(&mut self, path: &Path, desde: u64) -> u64 {
        let tope = self.tope;
        self.leer_hasta(path, desde, tope).0
    }

    /// Lee lo nuevo de `path` desde `desde` (o desde donde quedó), hasta `max` bytes; no pasa de un renglón sin `\n`;
    /// uno más corto que lo leído es otro y se lee de nuevo. Los tokens contados y los bytes leídos.
    fn leer_hasta(&mut self, path: &Path, desde: u64, max: u64) -> (u64, u64) {
        let tope = self.tope;
        let ficha = self
            .fichas
            .entry(path.to_path_buf())
            .or_insert_with(|| Ficha {
                hasta: desde,
                ..Ficha::default()
            });
        if !path.is_file() {
            return (ficha.tokens, 0);
        }
        let Ok(mut f) = File::open(path) else {
            return (ficha.tokens, 0);
        };
        let largo = f.metadata().map_or(0, |m| m.len());
        if largo < ficha.hasta {
            *ficha = Ficha::default();
        }
        let mut leido = Vec::new();
        let pedazo = (largo - ficha.hasta).min(max);
        if pedazo == 0
            || f.seek(SeekFrom::Start(ficha.hasta)).is_err()
            || f.take(pedazo).read_to_end(&mut leido).is_err()
        {
            return (ficha.tokens, 0);
        }
        let mut usado = 0;
        for renglon in leido.split_inclusive(|&b| b == b'\n') {
            let Some(linea) = renglon.strip_suffix(b"\n") else {
                break;
            };
            usado += renglon.len();
            if !std::mem::take(&mut ficha.saltando) {
                let n = tokens_de_linea(linea, &mut ficha.vistos);
                ficha.tokens = ficha.tokens.saturating_add(n);
            }
        }
        // Un renglón que no cupo en el tope entero de un archivo no cabrá nunca: se salta. Si no cupo en lo que le
        // quedaba a la vuelta, se lee en la siguiente.
        if usado == 0 && leido.len() as u64 == tope {
            usado = leido.len();
            ficha.saltando = true;
        }
        ficha.hasta += usado as u64;
        (ficha.tokens, leido.len() as u64)
    }

    /// Los de cada sesión (desde su `inicio`) y de cada subagente atados a alguno de `planes`, por quién (`Tokens`), sin
    /// leer más de `MAX_VUELTA` entre todos; olvida los que ya no están. Uno que no alcanzó a leerse se queda con su
    /// cuenta. Un subagente que ya no se ve en el segundo `ahora` (`se_ve`, con lo que dicen sus `metas`) no se lee.
    pub fn al_dia(
        &mut self,
        sesiones: &BTreeMap<String, Sesion>,
        planes: &[Plan],
        metas: &Metas,
        ahora: u64,
    ) -> Tokens {
        let mut leer = BTreeMap::new();
        let mut de = Vec::new();
        for atado in atar(sesiones, planes).values().flatten() {
            let (sid, sub) = match atado {
                Atado::Sesion(sid) => (sid, None),
                Atado::Sub(sid, aid, _) => (sid, Some(aid)),
            };
            let Some(s) = sesiones.get(sid) else {
                continue;
            };
            let ruta = match sub {
                None => s.transcript.clone().map(|t| (t, s.inicio)),
                Some(aid) => s
                    .subagentes
                    .iter()
                    .find(|x| x.id == *aid)
                    .filter(|x| se_ve(terminado(metas, s, x), ahora))
                    .and_then(|x| transcript_de(x, s))
                    .map(|t| (t, 0)),
            };
            if let Some((t, desde)) = ruta {
                leer.insert(t.clone(), desde);
                de.push(((sid.clone(), sub.cloned().unwrap_or_default()), t));
            }
        }
        let mut quedan = self.vuelta;
        let mut cuentas = BTreeMap::new();
        for (path, desde) in leer {
            let n = if quedan == 0 {
                self.fichas.get(&path).map_or(0, |f| f.tokens)
            } else {
                let (n, leidos) = self.leer_hasta(&path, desde, quedan.min(self.tope));
                quedan = quedan.saturating_sub(leidos);
                n
            };
            cuentas.insert(path, n);
        }
        self.fichas.retain(|path, _| cuentas.contains_key(path));
        de.into_iter()
            .filter_map(|(quien, t)| Some((quien, *cuentas.get(&t)?)))
            .collect()
    }
}

/// Los tokens de cada agente, por (sesión, subagente); el subagente vacío es la sesión misma.
pub type Tokens = BTreeMap<(String, String), u64>;

/// Lo que dice el `meta.json` de un subagente, por (sesión, subagente): si terminó.
pub type Metas = BTreeMap<(String, String), bool>;

/// El `meta.json` de los subagentes atados a alguno de `planes` que todavía cuentan en el segundo `ahora`: los que no
/// terminaron, los que terminaron hace LISTO_VIDA o menos, y los que se movieron después de terminar (pudieron
/// reanudarse). Lee disco: va en el hilo que lee, no en el bucle del plugin.
pub fn metas(sesiones: &BTreeMap<String, Sesion>, planes: &[Plan], ahora: u64) -> Metas {
    let mut metas = Metas::new();
    for atado in atar(sesiones, planes).values().flatten() {
        let Atado::Sub(sid, aid, _) = atado else {
            continue;
        };
        let Some(s) = sesiones.get(sid) else {
            continue;
        };
        let Some(sub) = s.subagentes.iter().find(|x| x.id == *aid) else {
            continue;
        };
        if sub
            .finished
            .is_some_and(|f| !se_ve(Some(f), ahora) && sub.last <= f)
        {
            continue;
        }
        if let Some(fin) = s.transcript.as_deref().and_then(|t| meta(t, aid)?.finished) {
            metas.insert((sid.clone(), aid.clone()), fin);
        }
    }
    metas
}

/// Cuándo terminó: con su Stop o, si su `meta.json` lo dice, con su última actividad; o sigue aunque un Stop haya
/// llegado, si el `meta.json` dice que se reanudó.
fn terminado(metas: &Metas, s: &Sesion, sub: &Subagente) -> Option<u64> {
    match metas.get(&(s.session.clone(), sub.id.clone())) {
        Some(true) => Some(sub.finished.unwrap_or(sub.last)),
        Some(false) => None,
        None => sub.finished,
    }
}

/// Si un agente que terminó en `fin` (o que no terminó) se ve en el segundo `ahora`.
fn se_ve(fin: Option<u64>, ahora: u64) -> bool {
    fin.is_none_or(|f| f + LISTO_VIDA >= ahora)
}

/// El transcript de un subagente: el de su `SubagentStop`, o junto al de su sesión,
/// `<transcript sin .jsonl>/subagents/agent-<id>.jsonl` (o en una subcarpeta de `subagents`).
pub fn transcript_de(sub: &Subagente, s: &Sesion) -> Option<PathBuf> {
    if let Some(t) = &sub.transcript {
        return Some(t.clone());
    }
    let id = file_name(&sub.id)?;
    let sesion = s.transcript.as_deref()?;
    if sesion.extension()? != "jsonl" {
        return None;
    }
    let carpeta = sesion.with_extension("").join("subagents");
    let nombre = format!("agent-{id}.jsonl");
    let ruta = carpeta.join(&nombre);
    if ruta.is_file() {
        return Some(ruta);
    }
    // En una subcarpeta; si no está en ninguna, todavía no se escribe y será la de arriba.
    let mut halladas = Vec::new();
    walk(&carpeta, DEPTH, &|n| n == nombre, &mut halladas);
    Some(halladas.into_iter().next().unwrap_or(ruta))
}

/// Quién trabaja en un plan: una sesión que lo dirige, o un subagente de una sesión, con la tarea de su etiqueta.
#[derive(Clone, Debug, PartialEq)]
pub enum Atado {
    Sesion(String),
    /// La sesión, el agente y la tarea.
    Sub(String, String, Option<u32>),
}

/// Por id de plan. Un subagente va al plan de su etiqueta; si no la trae, al único plan vivo (le falta algo y cambió en
/// las últimas 24 h) que dirige su sesión; si no, a ninguno. Uno con una etiqueta que no da con un plan no va a ninguno.
/// Una sesión va a cada plan cuyo `session` es ella.
pub fn atar(sesiones: &BTreeMap<String, Sesion>, planes: &[Plan]) -> BTreeMap<String, Vec<Atado>> {
    let mut atados: BTreeMap<String, Vec<Atado>> = BTreeMap::new();
    for s in sesiones.values() {
        let suyos: Vec<&Plan> = planes
            .iter()
            .filter(|p| p.session.as_deref() == Some(s.session.as_str()))
            .collect();
        for p in &suyos {
            let sesion = Atado::Sesion(s.session.clone());
            atados.entry(p.id.clone()).or_default().push(sesion);
        }
        let mut vivos = suyos.iter().filter(|p| p.sigue() && !p.viejo);
        let unico = match (vivos.next(), vivos.next()) {
            (Some(p), None) => Some(*p),
            _ => None,
        };
        for sub in &s.subagentes {
            let (plan, tarea) = match &sub.etiqueta {
                Some((id, n)) => (de_la_etiqueta(planes, id, *n), Some(*n)),
                None => (unico, None),
            };
            if let Some(p) = plan {
                let atado = Atado::Sub(s.session.clone(), sub.id.clone(), tarea);
                atados.entry(p.id.clone()).or_default().push(atado);
            }
        }
    }
    atados
}

/// El plan de la etiqueta `plan: <id> · tarea: <n>`: el del archivo `id` o, si el archivo lleva varios, el único de
/// ellos que tiene la tarea `n`.
fn de_la_etiqueta<'a>(planes: &'a [Plan], id: &str, n: u32) -> Option<&'a Plan> {
    let del_archivo: Vec<&Plan> = planes.iter().filter(|p| p.es_de(id)).collect();
    if let [p] = del_archivo.as_slice() {
        return Some(p);
    }
    let mut con = del_archivo
        .into_iter()
        .filter(|p| p.tasks.iter().any(|t| t.n == n));
    match (con.next(), con.next()) {
        (Some(p), None) => Some(p),
        _ => None,
    }
}

/// El papel de un subagente: su tipo; si es el genérico, su descripción; si no hay ninguna, «agente».
pub fn papel(tipo: &str, description: &str, lang: &str) -> String {
    if !tipo.is_empty() && tipo != "general-purpose" {
        tipo.to_string()
    } else if !description.is_empty() {
        description.to_string()
    } else {
        t(lang, "agente").to_string()
    }
}

/// Lo que se sabe por dentro en una vuelta: las sesiones, a qué plan va cada una y sus tokens.
pub struct Dentro<'a> {
    pub sesiones: &'a BTreeMap<String, Sesion>,
    pub atados: BTreeMap<String, Vec<Atado>>,
    /// De `Fichas::al_dia`.
    pub tokens: &'a Tokens,
    /// El nombre de cada sesión, por su id.
    pub nombres: &'a BTreeMap<String, String>,
    pub lang: &'static str,
    pub ahora: u64,
    /// De `metas`.
    pub metas: &'a Metas,
}

impl<'a> Dentro<'a> {
    /// Con lo que ya se leyó: no toca disco.
    pub fn new(
        sesiones: &'a BTreeMap<String, Sesion>,
        planes: &[Plan],
        tokens: &'a Tokens,
        metas: &'a Metas,
        nombres: &'a BTreeMap<String, String>,
        lang: &'static str,
        ahora: u64,
    ) -> Dentro<'a> {
        Dentro {
            sesiones,
            atados: atar(sesiones, planes),
            tokens,
            nombres,
            lang,
            ahora,
            metas,
        }
    }

    /// Los agentes y el hilo de `plan`. `manda` es la sesión de quien mira (el taisho, o la de la tarjeta): ella no sale
    /// como agente. Solo cuentan las sesiones que corren en un panel (`corre`, o su `pane` si `panes.knows` y no se sabe
    /// de otra sesión en él).
    pub fn de(
        &self,
        plan: &Plan,
        manda: Option<&str>,
        panes: &Panes,
        relanzar: &Relaunches,
    ) -> (Vec<PlanAgent>, Vec<ThreadMsg>) {
        let Some(atados) = self.atados.get(&plan.id) else {
            return (Vec::new(), Vec::new());
        };
        // Su `pane` cuenta mientras no se sepa qué corre en él: si ya corre otra sesión, o Claude Code salió, la suya se
        // cerró.
        let en_panel = |s: &Sesion| {
            panes.refs().any(|p| corre(&s.session, p, panes, relanzar))
                || s.pane
                    .as_deref()
                    .is_some_and(|p| panes.knows(p) && relanzar.session(p).is_none())
        };
        let mut agentes = Vec::new();
        for atado in atados {
            match atado {
                Atado::Sesion(sid) => {
                    let s = self.sesiones.get(sid);
                    if manda == Some(sid.as_str()) || !plan.sigue() {
                        continue;
                    }
                    if let Some(s) = s.filter(|s| en_panel(s)) {
                        agentes.push(self.sesion(plan, s, panes, relanzar));
                    }
                }
                Atado::Sub(sid, aid, tarea) => {
                    let Some(s) = self.sesiones.get(sid).filter(|s| en_panel(s)) else {
                        continue;
                    };
                    let Some(sub) = s.subagentes.iter().find(|x| x.id == *aid) else {
                        continue;
                    };
                    let finished = terminado(self.metas, s, sub);
                    if se_ve(finished, self.ahora) {
                        agentes.push(self.subagente(s, sub, *tarea, finished));
                    }
                }
            }
        }
        // Los que se quedan: primero los que trabajan, de ellos los quietos (son los que hay que ver) y, de cada lado, los
        // que se movieron al último. Se ven en el orden en que empezaron, para que no cambien de lugar a cada paso.
        let quieto =
            |a: &PlanAgent| a.finished.is_none() && self.ahora.saturating_sub(a.last) >= QUIETO;
        agentes.sort_by_key(|a| (a.finished.is_some(), !quieto(a), Reverse(a.last)));
        agentes.truncate(MAX_AGENTES);
        agentes.sort_by_key(|a| (a.finished.is_some(), a.started));
        (agentes, self.hilo(atados, manda))
    }

    fn sesion(&self, plan: &Plan, s: &Sesion, panes: &Panes, relanzar: &Relaunches) -> PlanAgent {
        let actual = plan.actual();
        let subs = s.subagentes.iter().map(|x| x.last);
        let pane = s.pane.clone().filter(|p| panes.knows(p));
        PlanAgent {
            id: s.session.clone(),
            kind: AgentKind::Session,
            role: t(self.lang, "sesion").to_string(),
            task: actual.map(|t| t.n),
            doing: self.hace(s.hace.as_ref()),
            stalled: self.espera(s.hace.as_ref()),
            started: actual.and_then(|t| t.started).map_or(s.started, epoca),
            last: subs.fold(s.last, u64::max),
            finished: None,
            tokens: self
                .tokens
                .get(&(s.session.clone(), String::new()))
                .copied(),
            pane: pane.or_else(|| plan.agente(panes, relanzar).cloned()),
            brief: String::new(),
            report: String::new(),
        }
    }

    fn subagente(
        &self,
        s: &Sesion,
        sub: &Subagente,
        tarea: Option<u32>,
        finished: Option<u64>,
    ) -> PlanAgent {
        let (doing, stalled) = match finished {
            Some(_) => {
                let renglon = sub.informe.lines().find(|l| !l.trim().is_empty());
                let doing = match renglon {
                    Some(r) => t(self.lang, "termino-con").replace("{arg}", &one_line(r, MAX_ARG)),
                    None => t(self.lang, "termino-solo").to_string(),
                };
                (doing, String::new())
            }
            None => (self.hace(sub.hace.as_ref()), self.espera(sub.hace.as_ref())),
        };
        PlanAgent {
            id: sub.id.clone(),
            kind: AgentKind::Subagent,
            role: papel(&sub.tipo, &sub.description, self.lang),
            task: tarea,
            doing,
            stalled,
            started: sub.started,
            last: sub.last,
            finished,
            tokens: self
                .tokens
                .get(&(s.session.clone(), sub.id.clone()))
                .copied(),
            pane: None,
            brief: cortar(&sub.encargo, MAX_DETALLE),
            report: cortar(&sub.informe, MAX_DETALLE),
        }
    }

    /// Lo que hace, en una línea: «corre cargo test».
    fn hace(&self, hace: Option<&Hace>) -> String {
        let Some(h) = hace else {
            return String::new();
        };
        let clave = match h.verbo {
            Verbo::Corre => "verbo-corre",
            Verbo::Lee => "verbo-lee",
            Verbo::Escribe => "verbo-escribe",
            Verbo::Busca => "verbo-busca",
            Verbo::Encarga => "verbo-encarga",
            Verbo::Manda => "verbo-manda",
            Verbo::Entrega => "verbo-entrega",
            Verbo::Usa => "verbo-usa",
        };
        t(self.lang, clave)
            .replace("{arg}", &h.arg)
            .trim_end()
            .to_string()
    }

    /// Lo que espera, si su herramienta sigue abierta: «espera cargo test».
    fn espera(&self, hace: Option<&Hace>) -> String {
        match hace {
            Some(h) if h.abierta && !h.arg.is_empty() => {
                t(self.lang, "espera-algo").replace("{arg}", &h.arg)
            }
            _ => String::new(),
        }
    }

    /// Los mensajes donde uno de los agentes del plan (sin contar a quien manda) es quien escribe o a quien le escriben,
    /// en orden de llegada, los últimos HILO_TARJETA.
    fn hilo(&self, atados: &[Atado], manda: Option<&str>) -> Vec<ThreadMsg> {
        let mut papeles: BTreeMap<&str, String> = BTreeMap::new();
        for atado in atados {
            match atado {
                Atado::Sesion(sid) if manda != Some(sid.as_str()) => {
                    papeles.insert(sid, t(self.lang, "sesion").to_string());
                }
                Atado::Sesion(_) => {}
                Atado::Sub(sid, aid, _) => {
                    let sub = self
                        .sesiones
                        .get(sid)
                        .and_then(|s| s.subagentes.iter().find(|x| x.id == *aid));
                    if let Some(x) = sub {
                        papeles.insert(aid, papel(&x.tipo, &x.description, self.lang));
                    }
                }
            }
        }
        let mut hilo = Vec::new();
        for s in self.sesiones.values() {
            for m in &s.hilo {
                let de = if m.de.is_empty() { &s.session } else { &m.de };
                let para = self.para(s, &m.para);
                // Entre la sesión y uno de sus subagentes (o un encargo que aún no tiene agente), el mensaje es del plan
                // del subagente: la sesión no lo lleva a los suyos.
                let suyo =
                    |x: &str| x.starts_with("tool:") || s.subagentes.iter().any(|a| a.id == x);
                let de = (!(m.de.is_empty() && suyo(&m.para))).then_some(de.as_str());
                let para = (!(m.para.is_empty() && suyo(&m.de))).then_some(para);
                let papel_de = |x: Option<&str>| papeles.get(x?);
                let (way, quien) = match (papel_de(para), papel_de(de)) {
                    (Some(p), _) => (Way::ToAgent, p),
                    (None, Some(p)) => (Way::FromAgent, p),
                    (None, None) => continue,
                };
                hilo.push((m.at, &s.session, m.seq, way, quien, &m.texto));
            }
        }
        hilo.sort_by_key(|&(at, sesion, seq, ..)| (at, sesion, seq));
        let sobran = hilo.len().saturating_sub(HILO_TARJETA);
        hilo.into_iter()
            .skip(sobran)
            .map(|(at, sesion, seq, way, quien, texto)| ThreadMsg {
                id: format!("{sesion}:{seq}"),
                at,
                way,
                who: quien.clone(),
                text: cortar(texto, MAX_MSG),
            })
            .collect()
    }

    /// El id del destino de un mensaje de `s`: «» es la sesión misma; un id se queda; un nombre de sesión, su id.
    fn para<'b>(&'b self, s: &'b Sesion, para: &'b str) -> &'b str {
        if para.is_empty() {
            return &s.session;
        }
        if self.sesiones.contains_key(para) || s.subagentes.iter().any(|x| x.id == para) {
            return para;
        }
        let nombre = self.nombres.iter().find(|(_, n)| n.as_str() == para);
        nombre.map_or(para, |(id, _)| id.as_str())
    }
}

/// Quita los mensajes más viejos (nunca el último de un plan) y, si no basta, corta `brief` y `report` a CORTO bytes,
/// hasta que la línea codificada mida `tope` o menos. Si aun así no cabe, queda lo más corto que dan los dos pasos.
/// Los planes ceden del último al primero: el tablero pone al final los terminados, y los que siguen son los que se miran.
pub fn recortar_tablero(card: &mut TaishoCard, tope: usize) {
    let largo = medida(card);
    let planes = card
        .plans
        .iter_mut()
        .rev()
        .map(|p| (&mut p.agents, &mut p.thread))
        .collect();
    recortar(largo, planes, tope);
}

/// Como `recortar_tablero`, la tarjeta de un plan.
pub fn recortar_plan(card: &mut PlanCard, tope: usize) {
    let largo = medida(card);
    recortar(largo, vec![(&mut card.agents, &mut card.thread)], tope);
}

/// Lo que mide la línea de `card`, con lo que va alrededor.
fn medida<T: Serialize>(card: &T) -> usize {
    encode(card).len() + SOBRE
}

/// Lo que mide `v` en JSON.
fn json<T: Serialize>(v: &T) -> usize {
    encode(v).len() - 1
}

/// Va restando de `largo` lo que se quita, sin volver a medir la tarjeta entera.
fn recortar(
    mut largo: usize,
    mut planes: Vec<(&mut Vec<PlanAgent>, &mut Vec<ThreadMsg>)>,
    tope: usize,
) {
    if largo <= tope {
        return;
    }
    // Cada mensaje que se puede quitar, del más viejo al más nuevo; el último de cada plan se queda.
    let mut viejos: Vec<(u64, usize, usize)> = planes
        .iter()
        .enumerate()
        .flat_map(|(i, (_, hilo))| {
            let quitables = hilo.len().saturating_sub(1);
            hilo[..quitables]
                .iter()
                .enumerate()
                .map(move |(j, m)| (m.at, i, j))
        })
        .collect();
    viejos.sort_unstable();
    let mut fuera: Vec<Vec<bool>> = planes.iter().map(|(_, h)| vec![false; h.len()]).collect();
    for (_, i, j) in viejos {
        if largo <= tope {
            break;
        }
        // Con su coma.
        largo = largo.saturating_sub(json(&planes[i].1[j]) + 1);
        fuera[i][j] = true;
    }
    for ((_, hilo), fuera) in planes.iter_mut().zip(&fuera) {
        let mut k = 0;
        hilo.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
    }
    for (agentes, _) in &mut planes {
        for a in agentes.iter_mut() {
            for texto in [&mut a.brief, &mut a.report] {
                if largo <= tope {
                    return;
                }
                let corto = cortar(texto, CORTO);
                largo = largo.saturating_sub(json(texto).saturating_sub(json(&corto)));
                *texto = corto;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    use serde_json::json;
    use tsuba_plugin::{FromPlugin, MAX_LINE, TaishoPlan, ToPlugin, encode};

    use super::*;
    use crate::avance::{Estado, Tarea};
    use crate::dentro::tests::scratch;
    use crate::dentro::{Hace, Mensaje, Verbo, evento};

    /// 100 + 20 + 1000 (lo leído del caché no cuenta).
    const L1: &str = r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":100,"output_tokens":20,"cache_creation_input_tokens":1000,"cache_read_input_tokens":5000}}}"#;
    /// 50 + 10.
    const L2: &str = r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-5-5","usage":{"input_tokens":50,"output_tokens":10}}}"#;
    /// 25 + 5.
    const L3: &str = r#"{"type":"assistant","message":{"id":"m3","model":"claude-opus-5-5","usage":{"input_tokens":25,"output_tokens":5}}}"#;
    /// 7.
    const L4: &str = r#"{"type":"assistant","message":{"id":"m4","model":"claude-opus-5-5","usage":{"output_tokens":7}}}"#;

    fn agregar(path: &Path, texto: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(texto.as_bytes()).unwrap();
    }

    fn renglones(lineas: &[&str]) -> String {
        lineas.iter().map(|l| format!("{l}\n")).collect()
    }

    #[test]
    fn tokens_are_read_from_where_they_were_left() {
        let dir = scratch("cuadrilla-donde");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2]));
        let mut fichas = Fichas::new();
        assert_eq!(fichas.leer(&t, 0), 1180);
        assert_eq!(fichas.leer(&t, 0), 1180, "sin nada nuevo, la misma cuenta");
        agregar(&t, &renglones(&[L3]));
        assert_eq!(fichas.leer(&t, 0), 1210);
        // Un renglón a medias (sin su `\n`) no cuenta ni se pasa: se lee entero cuando se cierra.
        let (mitad, resto) = L4.split_at(30);
        agregar(&t, mitad);
        assert_eq!(fichas.leer(&t, 0), 1210);
        let largo = renglones(&[L1, L2, L3]).len() as u64;
        assert_eq!(fichas.fichas[&t].hasta, largo);
        agregar(&t, &format!("{resto}\n"));
        assert_eq!(fichas.leer(&t, 0), 1217);
    }

    #[test]
    fn a_long_transcript_is_read_in_steps() {
        let dir = scratch("cuadrilla-pasos");
        let t = dir.join("s-1.jsonl");
        let lineas: Vec<String> = (0..120)
            .map(|i| {
                format!(
                    r#"{{"type":"assistant","message":{{"id":"m{i}","model":"claude-opus-5-5","usage":{{"input_tokens":{i},"output_tokens":1}}}}}}"#
                )
            })
            .collect();
        let todo = lineas.iter().map(|l| format!("{l}\n")).collect::<String>();
        assert!(todo.len() > 10 << 10, "pesa {}", todo.len());
        agregar(&t, &todo);
        let total: u64 = (0..120).map(|i| i + 1).sum();
        let mut fichas = Fichas::con_tope(1024);
        let (mut antes, mut lecturas) = (0, 0);
        let cuenta = loop {
            let cuenta = fichas.leer(&t, 0);
            let hasta = fichas.fichas[&t].hasta;
            assert!(
                hasta - antes <= 1024,
                "una lectura avanzó {}",
                hasta - antes
            );
            if hasta == antes {
                break cuenta;
            }
            antes = hasta;
            lecturas += 1;
        };
        assert!(lecturas >= 10, "{lecturas} lecturas");
        assert_eq!(antes, todo.len() as u64);
        assert_eq!(cuenta, total);
    }

    #[test]
    fn a_line_longer_than_the_cap_is_skipped() {
        let dir = scratch("cuadrilla-enorme");
        let t = dir.join("s-1.jsonl");
        let enorme = format!(
            r#"{{"type":"assistant","message":{{"id":"mx","model":"claude-opus-5-5","usage":{{"input_tokens":999}}}},"relleno":"{}"}}"#,
            "x".repeat(3000)
        );
        agregar(&t, &renglones(&[L1, &enorme, L2]));
        let mut fichas = Fichas::con_tope(1024);
        let mut cuenta = 0;
        for _ in 0..10 {
            cuenta = fichas.leer(&t, 0);
        }
        assert_eq!(cuenta, 1180);
        assert_eq!(fichas.fichas[&t].hasta, fs::metadata(&t).unwrap().len());
    }

    #[test]
    fn a_shorter_file_starts_again() {
        let dir = scratch("cuadrilla-corto");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2, L3]));
        let mut fichas = Fichas::new();
        assert_eq!(fichas.leer(&t, 0), 1210);
        // Otro archivo con el mismo nombre, más corto: su `m1` es otro y cuenta de nuevo.
        fs::write(&t, renglones(&[L1])).unwrap();
        assert_eq!(fichas.leer(&t, 0), 1120);
        assert_eq!(fichas.fichas[&t].hasta, renglones(&[L1]).len() as u64);
    }

    #[test]
    fn a_session_counts_from_where_tsuba_first_saw_it() {
        let dir = scratch("cuadrilla-inicio");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2, L3]));
        let sub = dir.join("s-1/subagents/agent-a1.jsonl");
        agregar(&sub, &renglones(&[L1, L4]));
        let sesion = Sesion {
            transcript: Some(t.clone()),
            inicio: renglones(&[L1, L2]).len() as u64,
            subagentes: vec![Subagente {
                id: "a1".into(),
                ..Subagente::default()
            }],
            ..Sesion::nueva("s-1", 0)
        };
        let sesiones = BTreeMap::from([("s-1".to_string(), sesion)]);
        let mut fichas = Fichas::new();
        let cuentas = fichas.al_dia(&sesiones, &[corte("s-1")], &Metas::new(), AHORA);
        assert_eq!(cuentas.get(&quien("s-1", "")), Some(&30), "solo la tercera");
        assert_eq!(
            cuentas.get(&quien("s-1", "a1")),
            Some(&1127),
            "el subagente, desde el principio"
        );
        assert_eq!(cuentas.len(), 2);
    }

    #[test]
    fn the_ones_that_are_gone_are_forgotten() {
        let dir = scratch("cuadrilla-olvida");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1]));
        let sesion = Sesion {
            transcript: Some(t.clone()),
            ..Sesion::nueva("s-1", 0)
        };
        let mut fichas = Fichas::new();
        let cuentas = fichas.al_dia(
            &BTreeMap::from([("s-1".to_string(), sesion)]),
            &[corte("s-1")],
            &Metas::new(),
            AHORA,
        );
        assert_eq!(cuentas.get(&quien("s-1", "")), Some(&1120));
        assert!(
            fichas
                .al_dia(&BTreeMap::new(), &[corte("s-1")], &Metas::new(), AHORA)
                .is_empty()
        );
        assert!(fichas.fichas.is_empty());
    }

    #[test]
    fn the_subagent_transcript_is_found() {
        let sesion = Sesion {
            transcript: Some(PathBuf::from("/p/-r/s-1.jsonl")),
            ..Sesion::nueva("s-1", 0)
        };
        let mut sub = Subagente {
            id: "a1".into(),
            ..Subagente::default()
        };
        assert_eq!(
            transcript_de(&sub, &sesion).as_deref(),
            Some(Path::new("/p/-r/s-1/subagents/agent-a1.jsonl"))
        );
        // El de su `SubagentStop` gana.
        sub.transcript = Some(PathBuf::from("/p/-r/s-1/subagents/otro/agent-a1.jsonl"));
        assert_eq!(
            transcript_de(&sub, &sesion).as_deref(),
            Some(Path::new("/p/-r/s-1/subagents/otro/agent-a1.jsonl"))
        );
        // Un id que no sirve de nombre de archivo, o una sesión sin transcript, no dan ruta.
        let raro = Subagente {
            id: "../a1".into(),
            ..Subagente::default()
        };
        assert_eq!(transcript_de(&raro, &sesion), None);
        assert_eq!(
            transcript_de(&Subagente::default(), &Sesion::nueva("s-1", 0)),
            None
        );
    }

    #[test]
    fn a_subagent_in_a_subfolder_is_found() {
        let dir = scratch("cuadrilla-subcarpeta");
        let t = dir.join("s-1.jsonl");
        let dentro = dir.join("s-1/subagents/flujo/agent-a2.jsonl");
        agregar(&dentro, &renglones(&[L4]));
        let sesion = Sesion {
            transcript: Some(t),
            ..Sesion::nueva("s-1", 0)
        };
        let sub = Subagente {
            id: "a2".into(),
            ..Subagente::default()
        };
        assert_eq!(transcript_de(&sub, &sesion), Some(dentro));
    }

    const T0: u64 = 1_797_000_000;
    const AHORA: u64 = T0 + 100;
    const CORTE: &str = "tsuba:2026-12-12-corte/Corte de caja";
    const RECIBOS: &str = "tsuba:2026-12-12-recibos/Recibos";

    fn a_los(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// El plan `name` del archivo `archivo`, que dirige `session`: tres tareas hechas, la 4 corre y faltan cuatro.
    fn plan(archivo: &str, name: &str, session: &str) -> Plan {
        Plan {
            id: format!("tsuba:{archivo}/{name}"),
            updated: a_los(T0),
            viejo: false,
            session: Some(session.into()),
            name: name.into(),
            number: None,
            worktree: None,
            branch: String::new(),
            tasks: (1..=8)
                .map(|n| Tarea {
                    n,
                    title: format!("tarea {n}"),
                    state: match n {
                        1..=3 => Estado::Approved,
                        4 => Estado::Implementing,
                        _ => Estado::Pending,
                    },
                    started: (n <= 4).then(|| a_los(T0 + u64::from(n) * 10)),
                    finished: None,
                    note: String::new(),
                })
                .collect(),
        }
    }

    fn corte(session: &str) -> Plan {
        plan("2026-12-12-corte", "Corte de caja", session)
    }

    fn recibos(session: &str) -> Plan {
        plan("2026-12-12-recibos", "Recibos", session)
    }

    fn terminado(mut p: Plan) -> Plan {
        for t in &mut p.tasks {
            t.state = Estado::Approved;
        }
        p
    }

    /// Un subagente genérico, «construye», que trabaja desde T0; con la etiqueta `plan: <id> · tarea: <n>` si se da.
    fn agente(id: &str, etiqueta: Option<(&str, u32)>) -> Subagente {
        Subagente {
            id: id.into(),
            tipo: "general-purpose".into(),
            description: "construye".into(),
            etiqueta: etiqueta.map(|(p, n)| (p.to_string(), n)),
            started: T0,
            last: T0 + 10,
            ..Subagente::default()
        }
    }

    fn sesion(id: &str, subagentes: Vec<Subagente>) -> Sesion {
        Sesion {
            subagentes,
            ..Sesion::nueva(id, T0)
        }
    }

    fn mapa(sesiones: Vec<Sesion>) -> BTreeMap<String, Sesion> {
        sesiones
            .into_iter()
            .map(|s| (s.session.clone(), s))
            .collect()
    }

    /// La llave de `Tokens` y `Metas`.
    fn quien(sesion: &str, agente: &str) -> (String, String) {
        (sesion.into(), agente.into())
    }

    fn sub_de(sesion: &str, agente: &str, tarea: Option<u32>) -> Atado {
        Atado::Sub(sesion.into(), agente.into(), tarea)
    }

    /// Los paneles y la sesión de Claude Code que corre en cada uno.
    #[derive(Default)]
    struct Mesa {
        panes: Panes,
        relanzar: Relaunches,
    }

    impl Mesa {
        fn con(corren: &[(&str, &str)]) -> Mesa {
            let mut mesa = Mesa::default();
            for (pane, session) in corren {
                mesa.claude(pane, session, Path::new("/r/kiosko"));
            }
            mesa
        }

        /// Claude Code en el panel, en la sesión y la carpeta que se dicen.
        fn claude(&mut self, pane: &str, session: &str, dir: &Path) {
            let abre = ToPlugin::PaneOpened {
                pane: pane.into(),
                cwd: None,
            };
            self.panes.apply(&abre, a_los(700));
            let stdin = json!({"session_id": session, "cwd": dir});
            let mut c = crate::lineas::parse(stdin.to_string().as_bytes()).unwrap();
            c.pane = Some(pane.into());
            self.relanzar.capture(&c);
            self.panes.capture(c, SystemTime::now());
        }
    }

    /// Los agentes y el hilo del plan `i`, sin tokens ni nombres, en el segundo AHORA, con los `meta.json` que leería el
    /// hilo lector.
    fn de(
        sesiones: &BTreeMap<String, Sesion>,
        planes: &[Plan],
        i: usize,
        manda: Option<&str>,
        mesa: &Mesa,
    ) -> (Vec<PlanAgent>, Vec<ThreadMsg>) {
        let (tokens, nombres) = (BTreeMap::new(), BTreeMap::new());
        let metas = metas(sesiones, planes, AHORA);
        let dentro = Dentro::new(sesiones, planes, &tokens, &metas, &nombres, "es", AHORA);
        dentro.de(&planes[i], manda, &mesa.panes, &mesa.relanzar)
    }

    fn ids(agentes: &[PlanAgent]) -> Vec<&str> {
        agentes.iter().map(|a| a.id.as_str()).collect()
    }

    #[test]
    fn a_labelled_agent_goes_to_its_plan_and_task() {
        let sesiones = mapa(vec![sesion(
            "s-1",
            vec![agente("a1", Some(("2026-12-12-corte", 7)))],
        )]);
        // Los dirige otra sesión, de la que no se sabe nada: basta la etiqueta.
        let atados = atar(&sesiones, &[corte("s-2"), recibos("s-2")]);
        assert_eq!(atados[CORTE], [sub_de("s-1", "a1", Some(7))]);
        assert!(!atados.contains_key(RECIBOS));
    }

    #[test]
    fn a_label_of_a_file_with_two_plans_goes_to_the_one_with_that_task() {
        let mut cierre = plan("2026-12-12-corte", "Cierre", "s-2");
        cierre.tasks.truncate(3);
        let planes = [corte("s-2"), cierre];
        for (tarea, va) in [(7, Some(CORTE)), (2, None)] {
            let sesiones = mapa(vec![sesion(
                "s-1",
                vec![agente("a1", Some(("2026-12-12-corte", tarea)))],
            )]);
            let atados = atar(&sesiones, &planes);
            let lo_tiene: Vec<&str> = atados.keys().map(String::as_str).collect();
            assert_eq!(
                lo_tiene,
                va.into_iter().collect::<Vec<_>>(),
                "tarea {tarea}"
            );
        }
    }

    #[test]
    fn two_plans_in_one_session_split_by_label() {
        let sesiones = mapa(vec![sesion(
            "s-1",
            vec![
                agente("a1", Some(("2026-12-12-corte", 1))),
                agente("a2", Some(("2026-12-12-recibos", 2))),
            ],
        )]);
        let planes = [corte("s-1"), recibos("s-1")];
        let atados = atar(&sesiones, &planes);
        let s1 = Atado::Sesion("s-1".into());
        assert_eq!(atados[CORTE], [s1.clone(), sub_de("s-1", "a1", Some(1))]);
        assert_eq!(atados[RECIBOS], [s1, sub_de("s-1", "a2", Some(2))]);
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        for (i, solo) in [(0, "a1"), (1, "a2")] {
            let (agentes, _) = de(&sesiones, &planes, i, Some("s-1"), &mesa);
            assert_eq!(ids(&agentes), [solo]);
        }
    }

    #[test]
    fn an_unlabeled_agent_with_two_plans_goes_nowhere() {
        let sesiones = mapa(vec![sesion("s-1", vec![agente("a3", None)])]);
        let atados = atar(&sesiones, &[corte("s-1"), recibos("s-1")]);
        assert_eq!(atados.len(), 2);
        let subs = atados.values().flatten();
        assert!(
            subs.into_iter().all(|a| matches!(a, Atado::Sesion(_))),
            "{atados:?}"
        );
    }

    #[test]
    fn an_unlabeled_agent_of_a_one_plan_session_is_its_plan() {
        let sesiones = mapa(vec![sesion("s-1", vec![agente("a1", None)])]);
        let s1 = Atado::Sesion("s-1".into());
        let solo = [s1.clone(), sub_de("s-1", "a1", None)];
        assert_eq!(atar(&sesiones, &[corte("s-1")])[CORTE], solo);
        // Otro plan suyo que ya terminó no cuenta: el vivo sigue siendo uno.
        let atados = atar(&sesiones, &[corte("s-1"), terminado(recibos("s-1"))]);
        assert_eq!(atados[CORTE], solo);
        assert_eq!(atados[RECIBOS], [s1]);
    }

    #[test]
    fn the_role_is_the_type_or_the_description() {
        assert_eq!(papel("Explore", "x", "es"), "Explore");
        assert_eq!(papel("general-purpose", "construye", "es"), "construye");
        assert_eq!(papel("", "revisa", "es"), "revisa");
        assert_eq!(papel("", "", "es"), "agente");
        assert_eq!(papel("general-purpose", "", "en"), "agent");
    }

    #[test]
    fn a_session_running_a_plan_is_an_agent() {
        let mut s2 = sesion("s-2", Vec::new());
        s2.transcript = Some(PathBuf::from("/p/s-2.jsonl"));
        s2.hace = Some(Hace {
            verbo: Verbo::Escribe,
            arg: "src/caja/corte.rs".into(),
            at: T0 + 5,
            ..Hace::default()
        });
        let sesiones = mapa(vec![sesion("s-1", Vec::new()), s2]);
        let planes = [corte("s-2"), terminado(recibos("s-2"))];
        let mesa = Mesa::con(&[("4127-1", "s-1"), ("4127-5", "s-2")]);
        let tokens = BTreeMap::from([(("s-2".to_string(), String::new()), 210_000)]);
        let (metas, nombres) = (Metas::new(), BTreeMap::new());
        let dentro = Dentro::new(&sesiones, &planes, &tokens, &metas, &nombres, "es", AHORA);
        let (agentes, _) = dentro.de(&planes[0], Some("s-1"), &mesa.panes, &mesa.relanzar);
        let a = &agentes[0];
        assert_eq!(
            (a.id.as_str(), a.kind, a.role.as_str(), a.task),
            ("s-2", AgentKind::Session, "sesión", Some(4))
        );
        assert_eq!(a.pane.as_deref(), Some("4127-5"));
        assert_eq!(a.doing, "escribe src/caja/corte.rs");
        assert_eq!(
            (a.started, a.finished, a.tokens),
            (T0 + 40, None, Some(210_000))
        );
        // Su plan terminado ya no la tiene.
        let (agentes, _) = dentro.de(&planes[1], Some("s-1"), &mesa.panes, &mesa.relanzar);
        assert!(agentes.is_empty());
    }

    #[test]
    fn a_session_s_own_pane_wins() {
        let mut s2 = sesion("s-2", Vec::new());
        s2.pane = Some("4127-7".into());
        let sesiones = mapa(vec![s2]);
        let planes = [corte("s-2")];
        let mut mesa = Mesa::con(&[("4127-5", "s-2")]);
        mesa.panes.apply(
            &ToPlugin::PaneOpened {
                pane: "4127-7".into(),
                cwd: None,
            },
            a_los(700),
        );
        let (agentes, _) = de(&sesiones, &planes, 0, None, &mesa);
        assert_eq!(agentes[0].pane.as_deref(), Some("4127-7"));
    }

    #[test]
    fn the_card_s_own_session_is_not_listed() {
        let sesiones = mapa(vec![sesion("s-2", vec![agente("a1", None)])]);
        let planes = [corte("s-2")];
        let mesa = Mesa::con(&[("4127-5", "s-2")]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-2"), &mesa);
        assert_eq!(ids(&agentes), ["a1"]);
        assert!(agentes.iter().all(|a| a.kind == AgentKind::Subagent));
    }

    #[test]
    fn a_long_tool_says_what_it_waits_for() {
        let mut a1 = agente("a1", None);
        a1.hace = Some(Hace {
            verbo: Verbo::Corre,
            arg: "cargo test".into(),
            abierta: true,
            at: T0 + 10,
            ..Hace::default()
        });
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let sesiones = mapa(vec![sesion("s-1", vec![a1.clone()])]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        let a = &agentes[0];
        assert_eq!(
            (a.doing.as_str(), a.stalled.as_str()),
            ("corre cargo test", "espera cargo test")
        );
        a1.hace.as_mut().unwrap().abierta = false;
        let sesiones = mapa(vec![sesion("s-1", vec![a1])]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert_eq!(
            (agentes[0].doing.as_str(), agentes[0].stalled.as_str()),
            ("corre cargo test", "")
        );
    }

    #[test]
    fn every_verb_says_what_it_does() {
        let mut s = sesion("s-1", Vec::new());
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        for (verbo, arg, dice) in [
            (Verbo::Lee, "src/a.rs", "lee src/a.rs"),
            (Verbo::Busca, "fn corte", "busca fn corte"),
            (Verbo::Encarga, "revisa", "encarga revisa"),
            (Verbo::Manda, "construye", "le escribe a construye"),
            (Verbo::Entrega, "", "entrega su informe"),
            (Verbo::Usa, "tsuba:avance", "usa tsuba:avance"),
        ] {
            let mut a1 = agente("a1", None);
            a1.hace = Some(Hace {
                verbo,
                arg: arg.into(),
                ..Hace::default()
            });
            s.subagentes = vec![a1];
            let sesiones = mapa(vec![s.clone()]);
            let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
            assert_eq!(agentes[0].doing, dice);
        }
    }

    #[test]
    fn a_session_whose_subagents_work_is_not_quieto() {
        let mut s2 = sesion("s-2", vec![agente("a1", None)]);
        s2.last = T0;
        s2.subagentes[0].last = T0 + 600;
        let sesiones = mapa(vec![s2]);
        let planes = [corte("s-2")];
        let mesa = Mesa::con(&[("4127-5", "s-2")]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        let sesion = agentes
            .iter()
            .find(|a| a.kind == AgentKind::Session)
            .unwrap();
        assert_eq!(sesion.last, T0 + 600);
    }

    #[test]
    fn agents_of_a_session_that_no_longer_runs_are_not_shown() {
        let mut s1 = sesion("s-1", vec![agente("a1", Some(("2026-12-12-corte", 4)))]);
        s1.pane = Some("4127-1".into());
        let sesiones = mapa(vec![s1]);
        let planes = [corte("s-1")];
        // Ni la corre ningún panel ni la app conoce el suyo.
        let (agentes, _) = de(&sesiones, &planes, 0, None, &Mesa::default());
        assert!(agentes.is_empty(), "{agentes:?}");
        // Su panel, que la app sí conoce, basta.
        let mut mesa = Mesa::default();
        mesa.panes.apply(
            &ToPlugin::PaneOpened {
                pane: "4127-1".into(),
                cwd: None,
            },
            a_los(700),
        );
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert_eq!(ids(&agentes), ["a1"]);
        // En ese panel corre ya otra sesión (o Claude Code salió de ella): la suya se cerró.
        mesa.claude("4127-1", "s-7", Path::new("/r/kiosko"));
        let (agentes, _) = de(&sesiones, &planes, 0, None, &mesa);
        assert!(agentes.is_empty(), "{agentes:?}");
    }

    #[test]
    fn finished_agents_stay_half_an_hour() {
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let mut a1 = agente("a1", None);
        a1.informe = "\nAprobado\nsin hallazgos".into();
        let mut a2 = agente("a2", None);
        a2.finished = Some(AHORA);
        for (hace, sale) in [(29, true), (31, false)] {
            a1.finished = Some(AHORA - hace * 60);
            let sesiones = mapa(vec![sesion("s-1", vec![a1.clone(), a2.clone()])]);
            let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
            let uno = agentes.iter().find(|a| a.id == "a1");
            assert_eq!(uno.is_some(), sale, "hace {hace} min");
            if let Some(a) = uno {
                assert_eq!(
                    (a.doing.as_str(), a.stalled.as_str()),
                    ("terminó: Aprobado", "")
                );
                assert_eq!(a.finished, a1.finished);
            }
            let dos = agentes.iter().find(|a| a.id == "a2").unwrap();
            assert_eq!(dos.doing, "terminó");
        }
    }

    #[test]
    fn at_most_six_agents_working_first() {
        let mut subs: Vec<Subagente> = (1..=8)
            .map(|i| Subagente {
                started: T0 + i,
                last: T0 + 10 + i,
                ..agente(&format!("a{i}"), None)
            })
            .collect();
        // Los tres primeros terminaron; de ellos, a2 es el que se movió al último.
        for (i, fin) in [(0, 20), (1, 50), (2, 30)] {
            subs[i].finished = Some(T0 + fin);
            subs[i].last = T0 + fin;
        }
        let sesiones = mapa(vec![sesion("s-1", subs)]);
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert_eq!(agentes.len(), MAX_AGENTES);
        assert_eq!(ids(&agentes), ["a4", "a5", "a6", "a7", "a8", "a2"]);

        // Siete sin terminar: el quieto (a1, el que lleva más sin moverse) no es el que se esconde.
        let mut subs: Vec<Subagente> = (1..=7)
            .map(|i| Subagente {
                started: T0 + i,
                last: T0 + 10 + i,
                ..agente(&format!("a{i}"), None)
            })
            .collect();
        subs[0].last = AHORA - QUIETO;
        let sesiones = mapa(vec![sesion("s-1", subs)]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert_eq!(ids(&agentes), ["a1", "a3", "a4", "a5", "a6", "a7"]);
    }

    #[test]
    fn the_meta_file_closes_and_reopens() {
        let dir = scratch("cuadrilla-meta");
        let mut s1 = sesion("s-1", vec![agente("a1", None), agente("a2", None)]);
        s1.transcript = Some(dir.join("s-1.jsonl"));
        // a1 no tuvo Stop, pero su meta.json dice que terminó; a2 tuvo uno de la vuelta anterior y ya se reanudó.
        s1.subagentes[1].finished = Some(T0 + 5);
        let escribe = |agente: &str, fin: serde_json::Value| {
            let ruta = dir.join(format!("s-1/subagents/agent-{agente}.meta.json"));
            fs::write(ruta, json!({"finished": fin}).to_string()).unwrap();
        };
        escribe("a1", json!(true));
        escribe("a2", json!(null));
        let sesiones = mapa(vec![s1]);
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (agentes, _) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        let fin = |id: &str| agentes.iter().find(|a| a.id == id).unwrap().finished;
        assert_eq!(fin("a1"), Some(T0 + 10), "con su última actividad");
        assert_eq!(fin("a2"), None);
    }

    #[test]
    fn only_the_meta_of_agents_that_count_is_read() {
        let dir = scratch("cuadrilla-metas");
        let viejo = AHORA - LISTO_VIDA - 1;
        // a1 trabaja; a2 terminó hace más de media hora y no se movió desde entonces; a3 también, pero se movió después.
        let mut s1 = sesion(
            "s-1",
            vec![
                agente("a1", None),
                Subagente {
                    finished: Some(viejo),
                    last: viejo,
                    ..agente("a2", None)
                },
                Subagente {
                    finished: Some(viejo - 60),
                    last: viejo,
                    ..agente("a3", None)
                },
            ],
        );
        s1.transcript = Some(dir.join("s-1.jsonl"));
        fs::create_dir_all(dir.join("s-1/subagents")).unwrap();
        for (agente, fin) in [
            ("a1", json!(true)),
            ("a2", json!(null)),
            ("a3", json!(null)),
        ] {
            let ruta = dir.join(format!("s-1/subagents/agent-{agente}.meta.json"));
            fs::write(ruta, json!({"finished": fin}).to_string()).unwrap();
        }
        let leidas = metas(&mapa(vec![s1]), &[corte("s-1")], AHORA);
        assert_eq!(
            leidas,
            Metas::from([(quien("s-1", "a1"), true), (quien("s-1", "a3"), false)])
        );
    }

    /// La sesión s-1 encargó a a1 (corte) y a a2 (recibos); a1 contestó.
    fn con_hilo() -> BTreeMap<String, Sesion> {
        let mut a2 = agente("a2", Some(("2026-12-12-recibos", 1)));
        a2.description = "revisa".into();
        let mut s1 = sesion("s-1", vec![agente("a1", Some(("2026-12-12-corte", 4))), a2]);
        let m = |seq: u64, de: &str, para: &str, texto: &str| Mensaje {
            seq,
            at: T0 + seq,
            de: de.into(),
            para: para.into(),
            texto: texto.into(),
        };
        s1.hilo = vec![
            m(1, "", "a1", "plan: 2026-12-12-corte · tarea: 4\nHaz la 4"),
            m(2, "a1", "", "Listo"),
            m(3, "", "a2", "plan: 2026-12-12-recibos · tarea: 1\nRevisa"),
        ];
        mapa(vec![s1])
    }

    #[test]
    fn the_thread_of_a_plan_has_its_briefs_and_reports() {
        let sesiones = con_hilo();
        let planes = [corte("s-1"), recibos("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (_, hilo) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        let de_cada = |h: &[ThreadMsg]| -> Vec<(String, Way, String)> {
            h.iter()
                .map(|m| (m.id.clone(), m.way, m.who.clone()))
                .collect()
        };
        assert_eq!(
            de_cada(&hilo),
            [
                ("s-1:1".into(), Way::ToAgent, "construye".into()),
                ("s-1:2".into(), Way::FromAgent, "construye".into())
            ]
        );
        assert_eq!((hilo[0].at, hilo[1].text.as_str()), (T0 + 1, "Listo"));
        let (_, hilo) = de(&sesiones, &planes, 1, Some("s-1"), &mesa);
        assert_eq!(
            de_cada(&hilo),
            [("s-1:3".into(), Way::ToAgent, "revisa".into())]
        );
        // Si mira otro (s-1 sale como agente de los dos planes), lo que s-1 le dice a a2 sigue sin ser del corte.
        let (_, hilo) = de(&sesiones, &planes, 0, Some("s-9"), &mesa);
        let ids: Vec<&str> = hilo.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["s-1:1", "s-1:2"]);
    }

    #[test]
    fn the_thread_keeps_the_last_ones() {
        let mut sesiones = con_hilo();
        let s1 = sesiones.get_mut("s-1").unwrap();
        // Mensajes que llegaron en otro orden que su `seq`.
        s1.hilo = (1..=20)
            .map(|seq| Mensaje {
                seq,
                at: T0 + 100 - seq,
                de: "a1".into(),
                texto: format!("m{seq}"),
                ..Mensaje::default()
            })
            .collect();
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (_, hilo) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert_eq!(hilo.len(), HILO_TARJETA);
        let textos: Vec<&str> = hilo.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(textos[0], "m12");
        assert_eq!(textos[HILO_TARJETA - 1], "m1");
    }

    #[test]
    fn a_message_never_passes_max_msg() {
        let mut sesiones = con_hilo();
        sesiones.get_mut("s-1").unwrap().hilo[1].texto = "ñ".repeat(10_000);
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (_, hilo) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        assert!(hilo[1].text.len() <= tsuba_plugin::MAX_MSG);
        assert!(hilo[1].text.ends_with('…'));
    }

    #[test]
    fn a_message_to_another_session_by_its_name() {
        let mut s1 = sesion("s-1", Vec::new());
        s1.hilo = vec![Mensaje {
            seq: 1,
            at: T0,
            para: "recibos".into(),
            texto: "¿Vas?".into(),
            ..Mensaje::default()
        }];
        let sesiones = mapa(vec![s1, sesion("s-2", Vec::new())]);
        let planes = [recibos("s-2")];
        let mesa = Mesa::con(&[("4127-1", "s-1"), ("4127-5", "s-2")]);
        let (tokens, metas) = (Tokens::new(), Metas::new());
        let nombres = BTreeMap::from([("s-2".to_string(), "recibos".to_string())]);
        let dentro = Dentro::new(&sesiones, &planes, &tokens, &metas, &nombres, "es", AHORA);
        let (_, hilo) = dentro.de(&planes[0], Some("s-1"), &mesa.panes, &mesa.relanzar);
        assert_eq!(hilo.len(), 1);
        assert_eq!(
            (hilo[0].way, hilo[0].who.as_str()),
            (Way::ToAgent, "sesión")
        );
    }

    #[test]
    fn without_send_message_the_thread_has_briefs_and_reports_only() {
        // De los hooks, como llegan: encargo, Start, una herramienta y Stop; ningún SendMessage.
        let mut s1 = Sesion::nueva("s-1", T0);
        for (at, ev) in [
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": "t1", "tool_input": {"subagent_type": "general-purpose",
                "description": "construye", "prompt": "plan: 2026-12-12-corte · tarea: 4\nHaz la 4"}}),
            json!({"hook_event_name": "SubagentStart", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose"}),
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "tool_name": "Bash", "tool_use_id": "u1", "tool_input": {"command": "cargo test"}}),
            json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a1",
                "last_assistant_message": "Listo: 12 pruebas"}),
        ]
        .into_iter()
        .enumerate()
        {
            let ev = evento(ev.to_string().as_bytes()).unwrap();
            s1.aplicar(&ev, Some("4127-1"), T0 + at as u64);
        }
        let sesiones = mapa(vec![s1]);
        let planes = [corte("s-1")];
        let mesa = Mesa::con(&[("4127-1", "s-1")]);
        let (agentes, hilo) = de(&sesiones, &planes, 0, Some("s-1"), &mesa);
        let ways: Vec<Way> = hilo.iter().map(|m| m.way).collect();
        assert_eq!(ways, [Way::ToAgent, Way::FromAgent]);
        assert_eq!(hilo[1].text, "Listo: 12 pruebas");
        assert!(hilo.iter().all(|m| m.who == "construye"));
        let a = &agentes[0];
        assert_eq!(
            (a.task, a.doing.as_str()),
            (Some(4), "terminó: Listo: 12 pruebas")
        );
        assert!(a.brief.starts_with("plan: 2026-12-12-corte"));
    }

    #[test]
    fn a_full_board_fits_in_one_line() {
        let comillas = |n: usize| "\"".repeat(n);
        let uno = PlanAgent {
            id: "a6f1c2d3e4b5a6f7".into(),
            role: "construye".into(),
            task: Some(4),
            doing: "corre cargo test --workspace".into(),
            started: T0,
            last: T0,
            brief: comillas(1024),
            report: comillas(1024),
            ..PlanAgent::default()
        };
        let plan = |i: usize| TaishoPlan {
            id: format!("tsuba:2026-12-12-plan-{i}/Plan {i}"),
            name: format!("Plan {i}"),
            total: 8,
            agents: vec![uno.clone(); MAX_AGENTES],
            thread: (0..40)
                .map(|j| ThreadMsg {
                    id: format!("s-1:{j}"),
                    at: T0 + j,
                    who: "construye".into(),
                    text: comillas(4096),
                    ..ThreadMsg::default()
                })
                .collect(),
            ..TaishoPlan::default()
        };
        let mut card = TaishoCard {
            id: "2026-12-12-kiosko".into(),
            title: "Kiosko".into(),
            plans: (0..16).map(plan).collect(),
            ..TaishoCard::default()
        };
        recortar_tablero(&mut card, TOPE_TARJETA);
        let linea = encode(&FromPlugin::TaishoCard {
            pane: "p".into(),
            card: Some(Box::new(card.clone())),
        });
        assert!(
            linea.len() <= TOPE_TARJETA && linea.len() < MAX_LINE,
            "{}",
            linea.len()
        );
        assert!(card.plans.iter().all(|p| !p.thread.is_empty()));
        assert!(
            card.plans
                .iter()
                .all(|p| p.thread.last().unwrap().id == "s-1:39")
        );
    }

    #[test]
    fn the_finished_plans_give_way_first() {
        let agente = PlanAgent {
            brief: "x".repeat(1024),
            report: "x".repeat(1024),
            ..PlanAgent::default()
        };
        // Como los arma el tablero: primero el que sigue, después el terminado.
        let plan = |id: &str, done| TaishoPlan {
            id: id.into(),
            done,
            total: 8,
            agents: vec![agente.clone()],
            thread: vec![ThreadMsg::default()],
            ..TaishoPlan::default()
        };
        let mut card = TaishoCard {
            plans: vec![plan("vivo", 3), plan("terminado", 8)],
            ..TaishoCard::default()
        };
        // Basta con cortar lo de un agente.
        let tope = medida(&card) - 1000;
        recortar_tablero(&mut card, tope);
        assert!(medida(&card) <= tope, "{}", medida(&card));
        let [vivo, terminado] = &card.plans[..] else {
            panic!("{:?}", card.plans);
        };
        let largos = |p: &TaishoPlan| (p.agents[0].brief.len(), p.agents[0].report.len());
        assert_eq!(largos(vivo), (1024, 1024));
        assert!(
            terminado.agents[0].brief.len() <= CORTO && terminado.agents[0].report.len() <= CORTO
        );
        // El último mensaje de cada plan se queda.
        assert!(card.plans.iter().all(|p| p.thread.len() == 1));
    }

    #[test]
    fn a_card_that_fits_is_left_alone() {
        let mut card = PlanCard {
            id: CORTE.into(),
            agents: vec![PlanAgent {
                brief: "x".repeat(1024),
                ..PlanAgent::default()
            }],
            thread: vec![ThreadMsg::default(); 3],
            ..PlanCard::default()
        };
        let antes = card.clone();
        recortar_plan(&mut card, TOPE_TARJETA);
        assert_eq!(card, antes);
        // Con un tope chico se van los mensajes viejos y, al final, se corta el encargo.
        recortar_plan(&mut card, 1100);
        assert_eq!(card.thread.len(), 1);
        assert!(card.agents[0].brief.len() <= 256);
        assert!(
            encode(&card).len() + SOBRE <= 1100,
            "{}",
            encode(&card).len()
        );
        // Uno que ni así cabe queda con lo más corto que dan los dos pasos.
        recortar_plan(&mut card, 100);
        assert_eq!(card.thread.len(), 1);
        assert!(card.agents[0].brief.len() <= 256);
    }

    #[test]
    fn only_the_transcripts_of_plan_agents_are_read() {
        let dir = scratch("cuadrilla-atados");
        let mut sesiones = Vec::new();
        for id in ["s-1", "s-2"] {
            let t = dir.join(format!("{id}.jsonl"));
            agregar(&t, &renglones(&[L1]));
            sesiones.push(Sesion {
                transcript: Some(t),
                ..Sesion::nueva(id, 0)
            });
        }
        // De s-1: a1 terminó hace media hora justa y todavía se ve; a2, hace más, y ya no. a3 no tuvo Stop, pero su
        // meta.json lo cerró y no se mueve hace más de media hora; a4 terminó hace más, pero el suyo dice que se reanudó.
        let viejo = AHORA - LISTO_VIDA - 1;
        let subs = [
            ("a1", Some(AHORA - LISTO_VIDA), T0),
            ("a2", Some(viejo), T0),
            ("a3", None, viejo),
            ("a4", Some(viejo), viejo),
        ];
        for (id, finished, last) in subs {
            agregar(
                &dir.join(format!("s-1/subagents/agent-{id}.jsonl")),
                &renglones(&[L1]),
            );
            sesiones[0].subagentes.push(Subagente {
                finished,
                last,
                ..agente(id, None)
            });
        }
        let metas = Metas::from([(quien("s-1", "a3"), true), (quien("s-1", "a4"), false)]);
        let mut fichas = Fichas::new();
        let cuentas = fichas.al_dia(&mapa(sesiones), &[corte("s-1")], &metas, AHORA);
        assert_eq!(
            cuentas.keys().collect::<Vec<_>>(),
            [&quien("s-1", ""), &quien("s-1", "a1"), &quien("s-1", "a4")],
            "s-2 no corre ningún plan; a2 y a3 ya no se ven"
        );
    }

    #[test]
    fn a_round_reads_at_most_its_budget() {
        let dir = scratch("cuadrilla-vuelta");
        let lineas: Vec<String> = (0..40)
            .map(|i| {
                format!(
                    r#"{{"type":"assistant","message":{{"id":"m{i}","model":"claude-opus-5-5","usage":{{"output_tokens":1}}}}}}"#
                )
            })
            .collect();
        let todo: String = lineas.iter().map(|l| format!("{l}\n")).collect();
        let mut subs = Vec::new();
        for i in 1..=3 {
            agregar(&dir.join(format!("s-1/subagents/agent-a{i}.jsonl")), &todo);
            subs.push(agente(&format!("a{i}"), None));
        }
        let s1 = Sesion {
            transcript: Some(dir.join("s-1.jsonl")),
            ..sesion("s-1", subs)
        };
        let sesiones = mapa(vec![s1]);
        let mut fichas = Fichas {
            vuelta: 1024,
            ..Fichas::con_tope(800)
        };
        let leido = |f: &Fichas| f.fichas.values().map(|f| f.hasta).sum::<u64>();
        let mut antes = 0;
        let mut vueltas = 0;
        let cuentas = loop {
            let cuentas = fichas.al_dia(&sesiones, &[corte("s-1")], &Metas::new(), AHORA);
            let ahora = leido(&fichas);
            assert!(ahora - antes <= 1024, "una vuelta leyó {}", ahora - antes);
            if ahora == antes {
                break cuentas;
            }
            (antes, vueltas) = (ahora, vueltas + 1);
        };
        assert!(vueltas >= 3, "{vueltas} vueltas");
        assert_eq!(antes, 3 * todo.len() as u64);
        // La sesión no tiene transcript todavía: 0.
        let subs = cuentas.iter().filter(|((_, agente), _)| !agente.is_empty());
        assert_eq!(
            subs.map(|(_, n)| *n).collect::<Vec<_>>(),
            [40, 40, 40],
            "{cuentas:?}"
        );
    }

    #[test]
    fn a_fifo_is_not_opened() {
        let dir = scratch("cuadrilla-fifo");
        let t = dir.join("s-1.jsonl");
        let c = std::ffi::CString::new(t.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let s1 = Sesion {
            transcript: Some(t.clone()),
            ..sesion("s-1", vec![agente("a1", None)])
        };
        fs::create_dir_all(dir.join("s-1/subagents")).unwrap();
        let meta = dir.join("s-1/subagents/agent-a1.meta.json");
        let m = std::ffi::CString::new(meta.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(m.as_ptr(), 0o600) }, 0);
        let sesiones = mapa(vec![s1]);
        let (listo, espera) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let cuentas = Fichas::new().al_dia(&sesiones, &[corte("s-1")], &Metas::new(), AHORA);
            let mesa = Mesa::con(&[("4127-1", "s-1")]);
            let agentes = de(&sesiones, &[corte("s-1")], 0, Some("s-1"), &mesa).0;
            let _ = listo.send((cuentas, agentes.len()));
        });
        let (cuentas, agentes) = espera
            .recv_timeout(Duration::from_secs(5))
            .expect("se congeló");
        assert_eq!(cuentas.get(&quien("s-1", "")), Some(&0));
        assert_eq!(agentes, 1);
    }
}
