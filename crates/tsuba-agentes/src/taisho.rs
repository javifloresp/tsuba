//! El tablero del taisho (docs/plugins.md, `taisho_card`): junta cada mando (mando.rs) con los avances de sus planes
//! (avance.rs) y con lo que se sabe de los paneles, y dice quién más puede tomarlo. Un clic en él, o que nadie elija a
//! tiempo, dice a quién se le pasa.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tsuba_plugin::{
    Choice, FromPlugin, PaneRef, PlanDone, PlanTask, Relief, RunState, Stage, Stuck, TaishoCard,
    TaishoPlan,
};

use crate::Avances;
use crate::avance::{Estado, MAX_FILE, MAX_TEXTO, Plan, archivos, corre, epoca};
use crate::cuadrilla::{Dentro, TOPE_TARJETA, recortar_tablero};
use crate::estado::{Agent, Panes};
use crate::lineas::{Relaunches, read_upto};
use crate::mando::{self, A, Eleccion, Mando};
use crate::transcripcion::one_line;

/// Dónde está cada carpeta que se miró para ofrecer el mando, por el `desde` de su oferta: se lee del disco una vez por
/// oferta, aunque el bucle del plugin dé mil vueltas.
#[derive(Default)]
pub struct Sitios(BTreeMap<(u64, PathBuf), Sitio>);

impl Sitios {
    fn de(&mut self, desde: u64, dir: &Path) -> &Sitio {
        self.0
            .entry((desde, dir.to_path_buf()))
            .or_insert_with(|| Sitio::leer(dir))
    }
}

/// Una carpeta, sin enlaces en su ruta, y la carpeta común de git de su proyecto, si está en uno.
#[derive(Clone)]
struct Sitio {
    dir: PathBuf,
    git: Option<PathBuf>,
}

impl Sitio {
    fn leer(dir: &Path) -> Sitio {
        // Una que ya no existe se queda como la dijeron.
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let git = git_comun(&dir);
        Sitio { dir, git }
    }

    /// Si `otro` es del proyecto de esta carpeta. Sin git, si es ella misma o está adentro.
    fn junta(&self, otro: &Sitio) -> bool {
        match &self.git {
            Some(git) => otro.git.as_ref() == Some(git),
            None => otro.dir.starts_with(&self.dir),
        }
    }
}

/// La carpeta de git que comparten el checkout principal y sus worktrees, desde `dir` hacia arriba. Lee archivos, sin
/// correr `git`.
fn git_comun(dir: &Path) -> Option<PathBuf> {
    let git = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|git| git.symlink_metadata().is_ok())?;
    if git.is_dir() {
        return git.canonicalize().ok();
    }
    let linea = |path: &Path| {
        // Solo si es un archivo: abrir una FIFO esperaría para siempre.
        let bytes = path.is_file().then(|| read_upto(path, MAX_FILE))??;
        let linea = String::from_utf8(bytes)
            .ok()?
            .lines()
            .next()?
            .trim()
            .to_owned();
        Some(linea)
    };
    // En un worktree, `.git` es un archivo que dice dónde está su carpeta, y esa, cuál es la común. Un submódulo no la
    // dice: es su propio proyecto.
    let gitdir = git
        .parent()?
        .join(linea(&git)?.strip_prefix("gitdir:")?.trim());
    let comun = match linea(&gitdir.join("commondir")) {
        Some(comun) => gitdir.join(comun),
        None => gitdir,
    };
    comun.canonicalize().ok()
}

/// Si el mando `m` lleva ese plan.
pub fn lleva(m: &Mando, plan: &Plan) -> bool {
    m.plans.iter().any(|id| plan.es_de(id))
}

/// Los planes que dirigía uno de los que mandaron antes pasan a quien manda: su avance sigue diciendo la sesión de antes
/// hasta que alguien avise otra vez.
pub fn entregar(mandos: &[(String, Mando)], planes: &mut [Plan]) {
    for plan in planes {
        let entregado = |m: &&Mando| {
            lleva(m, plan) && plan.session.as_ref().is_some_and(|s| m.antes.contains(s))
        };
        if let Some(m) = mandos.iter().map(|(_, m)| m).find(entregado) {
            plan.session = Some(m.session.clone());
        }
    }
}

/// Si a `m` le falta algún plan. Uno sin avisos, o sin tareas todavía, sigue.
fn sigue(m: &Mando, planes: &[Plan]) -> bool {
    m.plans.iter().any(|id| {
        let mut suyos = planes.iter().filter(|p| p.es_de(id)).peekable();
        suyos.peek().is_none() || suyos.any(|p| p.tasks.is_empty() || p.sigue())
    })
}

/// Quién puede tomar el mando `id`, si se ofrece: las sesiones de Claude Code del mismo proyecto que se sabe cuánto
/// contexto llevan. Primero las libres, de la que más tiene a la que menos, y luego las ocupadas. También está ocupada la
/// que dirige otro mando o un plan, si siguen: aunque su turno diga que terminó, espera a sus subagentes. Y la que se
/// eligió para otro mando, mientras le quede tiempo para tomarlo.
pub fn candidatos(
    id: &str,
    m: &Mando,
    avances: &Avances,
    panes: &Panes,
    relanzar: &Relaunches,
    sitios: &mut Sitios,
    ahora: u64,
) -> Vec<Choice> {
    let Avances {
        planes,
        mandos,
        elegidos,
        nombres,
        ..
    } = avances;
    let Some(relevo) = &m.relevo else {
        return Vec::new();
    };
    let dirige = |session: &str| {
        mandos
            .iter()
            .any(|(_, otro)| otro.session == session && sigue(otro, planes))
            || planes
                .iter()
                .any(|p| p.session.as_deref() == Some(session) && p.sigue() && !p.viejo)
    };
    let elegido_en_otro = |session: &str| {
        mandos.iter().any(|(otro, m)| {
            otro != id
                && mando::respuesta(m, elegidos.get(otro)).is_some_and(|(_, e)| {
                    matches!(&e.a, A::Agente { session: s, .. } if s == session) && e.vigente(ahora)
                })
        })
    };
    let root = sitios.de(relevo.desde, &m.root).clone();
    let mut choices: Vec<Choice> = Vec::new();
    for pane in panes.refs() {
        if panes.agent(pane) != Some(Agent::Claude) {
            continue;
        }
        let (Some(session), Some(usado), Some(dir)) =
            (relanzar.session(pane), panes.ctx(pane), panes.dir(pane))
        else {
            continue;
        };
        if session == m.session || !root.junta(sitios.de(relevo.desde, dir)) {
            continue;
        }
        let busy = matches!(
            panes.estado(pane),
            Some((RunState::Working | RunState::Blocked, ..))
        ) || dirige(session)
            || elegido_en_otro(session);
        // La misma sesión en dos paneles es una sola.
        if let Some(ya) = choices.iter_mut().find(|c| c.id == session) {
            ya.busy |= busy;
            continue;
        }
        choices.push(Choice {
            id: session.to_owned(),
            name: nombres
                .get(session)
                .cloned()
                .unwrap_or_else(|| de_carpeta(dir)),
            free: 1.0 - usado,
            busy,
        });
    }
    choices.sort_by(|a, b| a.busy.cmp(&b.busy).then(b.free.total_cmp(&a.free)));
    choices
}

/// Cómo se le dice a una sesión sin nombre: el de su carpeta.
fn de_carpeta(dir: &Path) -> String {
    let nombre = dir.file_name().unwrap_or(dir.as_os_str());
    one_line(&nombre.to_string_lossy(), MAX_TEXTO)
}

/// El tablero de cada panel donde corre quien manda; de varios mandos, el que ofrece el relevo, luego los que tienen
/// planes antes que los vacíos y, entre iguales, el que cambió después. Cada plan lleva quién trabaja en él por dentro
/// (`dentro`), y el tablero se recorta a TOPE_TARJETA.
pub fn tarjetas(
    avances: &Avances,
    panes: &Panes,
    relanzar: &Relaunches,
    sitios: &mut Sitios,
    ahora: u64,
    dentro: &Dentro,
) -> BTreeMap<PaneRef, TaishoCard> {
    let mandos = &avances.mandos;
    // Lo que se leyó para una oferta se va con ella.
    sitios.0.retain(|(desde, _), _| {
        mandos
            .iter()
            .any(|(_, m)| m.relevo.as_ref().is_some_and(|r| r.desde == *desde))
    });
    let mut suyos: BTreeMap<&PaneRef, &(String, Mando)> = BTreeMap::new();
    for mando in mandos {
        let manda = |pane: &&PaneRef| corre(&mando.1.session, pane, panes, relanzar);
        if let Some(pane) = panes.refs().find(manda) {
            let suyo = suyos.entry(pane).or_insert(mando);
            // El que ofrece el relevo gana, para que su oferta se vea; luego, uno con planes a uno sin ellos, aunque
            // el vacío haya cambiado después.
            let pesa = |m: &Mando| (m.relevo.is_some(), !m.plans.is_empty(), m.updated);
            if pesa(&mando.1) > pesa(&suyo.1) {
                *suyo = mando;
            }
        }
    }
    suyos
        .into_iter()
        .map(|(pane, (id, m))| {
            let relief = m.relevo.as_ref().map(|_| Relief {
                choices: candidatos(id, m, avances, panes, relanzar, sitios, ahora),
                // Si quien manda se cerró, nadie más diría que no lo tomaron.
                chosen: avances
                    .elegidos
                    .get(id)
                    .filter(|e| e.vigente(ahora))
                    .and_then(|e| match &e.a {
                        A::Nuevo => Some(String::new()),
                        // Vacío se leería como uno nuevo.
                        A::Agente { name, dir, .. } => Some(
                            name.clone()
                                .filter(|n| !n.is_empty())
                                .unwrap_or_else(|| de_carpeta(dir)),
                        ),
                        A::Nadie => None,
                    }),
            });
            let mut card = TaishoCard {
                id: id.clone(),
                title: m.title.clone(),
                started: m.started,
                taken: m.tomado,
                ctx: panes.ctx(pane),
                stuck: match panes.estado(pane) {
                    Some((RunState::Blocked, kind, since)) => Some(Stuck::Waiting {
                        kind,
                        since: epoca(since),
                    }),
                    _ => None,
                },
                plans: renglones(m, &avances.planes, pane, panes, relanzar, dentro),
                relief,
            };
            recortar_tablero(&mut card, TOPE_TARJETA);
            (pane.clone(), card)
        })
        .collect()
}

/// Los planes de `m`, que manda desde el panel `pane`, con sus agentes menos quien manda: primero los que siguen y
/// después los terminados, cada grupo en el orden del mando. De un archivo con varios van todos, y uno sin archivo lleva
/// su id del mando y nada más.
fn renglones(
    m: &Mando,
    planes: &[Plan],
    pane: &PaneRef,
    panes: &Panes,
    relanzar: &Relaunches,
    dentro: &Dentro,
) -> Vec<TaishoPlan> {
    let renglon = |p: &Plan| {
        let agente = p.agente(panes, relanzar);
        let (agents, thread) = dentro.de(p, Some(&m.session), panes, relanzar);
        TaishoPlan {
            id: p.id.clone(),
            name: p.name.clone(),
            done: p
                .tasks
                .iter()
                .filter(|t| t.state == Estado::Approved)
                .count() as u32,
            total: p.tasks.len() as u32,
            current: p.actual().map(PlanTask::from),
            stage: p.actual().and_then(|t| match t.state {
                Estado::Implementing => Some(Stage::Building),
                Estado::Reviewing => Some(Stage::Reviewing),
                Estado::Fixing => Some(Stage::Fixing),
                _ => None,
            }),
            next: p
                .tasks
                .iter()
                .find(|t| t.state == Estado::Pending)
                .map(|t| t.title.clone()),
            // La que terminó después; sin horas, la última del plan.
            last: p
                .tasks
                .iter()
                .filter(|t| t.state == Estado::Approved)
                .max_by_key(|t| t.finished)
                .map(PlanDone::from),
            // El archivo puede llevar otros planes, que lo cambian aunque este ya acabara.
            updated: epoca(
                p.tasks
                    .iter()
                    .filter_map(|t| t.finished)
                    .max()
                    .filter(|_| !p.sigue())
                    .unwrap_or(p.updated),
            ),
            agent: agente.cloned(),
            // Lo que espera quien manda va una vez, en la tarjeta: en sus planes solo queda la nota.
            stuck: p.stuck(agente.filter(|a| *a != pane), panes),
            agents,
            thread,
        }
    };
    let mut renglones = Vec::new();
    for id in &m.plans {
        let antes = renglones.len();
        renglones.extend(planes.iter().filter(|p| p.es_de(id)).map(renglon));
        if renglones.len() == antes {
            renglones.push(TaishoPlan {
                id: id.clone(),
                name: id.clone(),
                done: 0,
                total: 0,
                current: None,
                stage: None,
                next: None,
                last: None,
                updated: 0,
                agent: None,
                stuck: None,
                agents: Vec::new(),
                thread: Vec::new(),
            });
        }
    }
    // Los que siguen van primero: el tablero esconde los últimos, y uno vivo detrás de muchos terminados no se vería.
    // Como en `sigue`, uno sin tareas, o sin archivo, no ha terminado.
    renglones.sort_by_key(|p| p.total > 0 && p.done == p.total);
    renglones
}

/// La capa de los clics del tablero, que dibuja la app.
pub const CAPA: &str = "taisho";

/// Con esta parte de su contexto libre, o más, le puede caer el mando a un agente sin que nadie lo elija.
const MITAD: f32 = 0.5;

/// El clic en el botón `relevo:<id del mando>:<nuevo | sesión>`: el mando, a quién se le pasa y, si es a uno nuevo, la
/// pestaña que hay que abrir cuando la elección ya esté guardada. `None` si ya no vale: el mando no se ofrece, quien se
/// eligió todavía tiene tiempo de tomarlo, o esa sesión no puede tomarlo ahora.
pub fn clic(
    button: &str,
    avances: &Avances,
    panes: &Panes,
    relanzar: &Relaunches,
    sitios: &mut Sitios,
    ahora: u64,
) -> Option<(String, Eleccion, Option<FromPlugin>)> {
    let (id, a) = button.strip_prefix("relevo:")?.split_once(':')?;
    let (_, m) = avances.mandos.iter().find(|(otro, _)| otro == id)?;
    let relevo = m.relevo.as_ref()?;
    // Después de «Nadie», o si nadie lo tomó a tiempo, el tablero sigue ofreciendo.
    if avances.elegidos.get(id).is_some_and(|e| e.vigente(ahora)) {
        return None;
    }
    let (a, abre) = if a == "nuevo" {
        let abre = FromPlugin::OpenTab {
            cwd: Some(m.root.clone()),
            text: Some(comando(id, &relevo.traspaso)),
        };
        (A::Nuevo, Some(abre))
    } else {
        candidatos(id, m, avances, panes, relanzar, sitios, ahora)
            .into_iter()
            .find(|c| c.id == a && !c.busy)?;
        (agente(a, avances, panes, relanzar)?, None)
    };
    let e = Eleccion {
        desde: relevo.desde,
        a,
        at: ahora,
    };
    Some((id.to_owned(), e, abre))
}

/// A quién le toca el mando `id` si su oferta venció sin respuesta: al libre con más contexto, si tiene al menos la
/// mitad, o a nadie. A uno nuevo no: su comando espera el Enter de alguien. Solo si quien manda corre en un panel de
/// esta app: el plugin de otra, o uno que todavía no conoce sus paneles, diría que no hay nadie. Si ninguno elige,
/// `--relevo` la cierra solo. Una vez por oferta: si el elegido no lo toma, el siguiente lo elige la persona.
pub fn vencido(
    id: &str,
    m: &Mando,
    avances: &Avances,
    panes: &Panes,
    relanzar: &Relaunches,
    sitios: &mut Sitios,
    ahora: u64,
) -> Option<Eleccion> {
    let relevo = m.relevo.as_ref().filter(|r| r.vencido)?;
    let aqui = |p: &PaneRef| corre(&m.session, p, panes, relanzar);
    if avances.elegidos.contains_key(id) || !panes.refs().any(aqui) {
        return None;
    }
    // Vienen del que tiene más contexto al que menos.
    let a = candidatos(id, m, avances, panes, relanzar, sitios, ahora)
        .into_iter()
        .find(|c| !c.busy && c.free >= MITAD)
        .and_then(|c| agente(&c.id, avances, panes, relanzar))
        .unwrap_or(A::Nadie);
    Some(Eleccion {
        desde: relevo.desde,
        a,
        at: ahora,
    })
}

/// La sesión `session`, que corre en algún panel, como se guarda en una elección. Con el nombre de su sesión o ninguno:
/// el de la carpeta, con el que sale en el tablero, no sirve para escribirle.
fn agente(session: &str, avances: &Avances, panes: &Panes, relanzar: &Relaunches) -> Option<A> {
    let pane = panes.refs().find(|p| corre(session, p, panes, relanzar))?;
    Some(A::Agente {
        session: session.to_owned(),
        name: avances.nombres.get(session).cloned(),
        dir: panes.dir(pane)?.to_path_buf(),
    })
}

/// Lo que se deja escrito para que un Claude Code nuevo tome el mando `id`. Va entre comillas simples, con `'` escrita
/// `'\''`: la shell lo lee como una sola palabra y no expande nada de la ruta.
pub fn comando(id: &str, traspaso: &Path) -> String {
    let dice = format!(
        "Toma el mando {id} con el skill tsuba:taisho. Traspaso: {}",
        traspaso.display()
    );
    format!("claude '{}'", dice.replace('\'', r"'\''"))
}

/// Lo que hay que decirle a la app para pasar de los tableros `antes` a los de `ahora`.
pub fn cambios(
    antes: &BTreeMap<PaneRef, TaishoCard>,
    ahora: &BTreeMap<PaneRef, TaishoCard>,
) -> Vec<FromPlugin> {
    let quita = antes.keys().filter(|p| !ahora.contains_key(*p));
    let pone = ahora
        .iter()
        .filter(|(p, card)| antes.get(*p) != Some(*card));
    quita
        .map(|p| (p, None))
        .chain(pone.map(|(p, card)| (p, Some(Box::new(card.clone())))))
        .map(|(pane, card)| FromPlugin::TaishoCard {
            pane: pane.clone(),
            card,
        })
        .collect()
}

/// El nombre de cada sesión de Claude Code, de `sessions/` en su carpeta `claude`. Son archivos internos suyos: lo que no
/// se entiende o no trae nombre se salta.
pub fn nombres(claude: &Path) -> BTreeMap<String, String> {
    #[derive(Deserialize)]
    struct Sesion {
        #[serde(rename = "sessionId")]
        id: String,
        name: String,
    }
    archivos(&claude.join("sessions"))
        .into_keys()
        .filter_map(|path| {
            let s: Sesion = serde_json::from_slice(&read_upto(&path, MAX_FILE)?).ok()?;
            let name = one_line(&s.name, MAX_TEXTO);
            (!name.is_empty()).then_some((s.id, name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, SystemTime};

    use tsuba_plugin::{BlockedKind, ToPlugin};

    use super::*;
    use crate::avance::Tarea;
    use crate::mando::Relevo;

    /// Una carpeta propia y vacía, sin enlaces en su ruta: las pruebas corren en paralelo.
    struct Casa(PathBuf);

    impl Casa {
        fn new(name: &str) -> Casa {
            let dir =
                std::env::temp_dir().join(format!("tsuba-taisho-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Casa(dir.canonicalize().unwrap())
        }

        fn carpeta(&self, ruta: &str) -> PathBuf {
            let dir = self.0.join(ruta);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// Un repositorio, con una carpeta `src`.
        fn repo(&self, name: &str) -> PathBuf {
            self.carpeta(&format!("{name}/.git"));
            self.carpeta(&format!("{name}/src"));
            self.0.join(name)
        }

        /// Un worktree de `repo`, como los deja git.
        fn worktree(&self, repo: &str, name: &str) -> PathBuf {
            let gitdir = self.carpeta(&format!("{repo}/.git/worktrees/{name}"));
            fs::write(gitdir.join("commondir"), "../..\n").unwrap();
            let dir = self.carpeta(name);
            fs::write(dir.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
            dir
        }
    }

    impl Drop for Casa {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Los paneles, y lo demás que el plugin sabe.
    #[derive(Default)]
    struct Mesa {
        panes: Panes,
        relanzar: Relaunches,
        nombres: BTreeMap<String, String>,
        sitios: Sitios,
    }

    impl Mesa {
        /// Claude Code en el panel, en la sesión y la carpeta que se dicen, con este contexto usado.
        fn claude(&mut self, pane: &str, session: &str, dir: &Path, usado: Option<f32>) {
            self.dice(ToPlugin::PaneOpened {
                pane: pane.into(),
                cwd: None,
            });
            let stdin = serde_json::json!({"session_id": session, "cwd": dir});
            let mut c = crate::lineas::parse(stdin.to_string().as_bytes()).unwrap();
            c.pane = Some(pane.into());
            c.ctx_used = usado;
            self.relanzar.capture(&c);
            self.panes.capture(c, SystemTime::now());
        }

        fn dice(&mut self, msg: ToPlugin) {
            self.panes.apply(&msg, a_los(700));
        }

        fn estado(&mut self, pane: &str, state: RunState) {
            self.dice(ToPlugin::ProgramStatus {
                pane: pane.into(),
                id: "s".into(),
                app: "claude-code".into(),
                state,
                kind: BlockedKind::Question,
                progress: None,
                title: String::new(),
                message: String::new(),
            });
        }

        /// El tablero de cada panel, sin nadie elegido.
        fn tableros(
            &mut self,
            mandos: &[(String, Mando)],
            planes: &[Plan],
        ) -> BTreeMap<PaneRef, TaishoCard> {
            self.con_elegido(mandos, planes, None)
        }

        fn con_elegido(
            &mut self,
            mandos: &[(String, Mando)],
            planes: &[Plan],
            elegido: Option<A>,
        ) -> BTreeMap<PaneRef, TaishoCard> {
            let elegidos = mandos.iter().zip(elegido).map(|((id, _), a)| elige(id, a));
            let avances = self.lee(mandos, planes, elegidos);
            let (panes, relanzar) = (&self.panes, &self.relanzar);
            let dentro = vacio(&avances);
            tarjetas(&avances, panes, relanzar, &mut self.sitios, 950, &dentro)
        }

        /// A quién se le ofrece el mando `m`, el único que hay.
        fn ofrece(&mut self, m: &Mando) -> Vec<Choice> {
            self.ofrece_con(m, &[], &[])
        }

        fn ofrece_con(
            &mut self,
            m: &Mando,
            otros: &[(String, Mando)],
            planes: &[Plan],
        ) -> Vec<Choice> {
            let mandos = [&[de("kiosko", m.clone())], otros].concat();
            let avances = self.lee(&mandos, planes, []);
            self.ofrece_a_los(950, &avances)
        }

        /// A quién se le ofrece, en el segundo `ahora`, el primer mando de los que se leyeron.
        fn ofrece_a_los(&mut self, ahora: u64, avances: &Avances) -> Vec<Choice> {
            let (id, m) = &avances.mandos[0];
            let (panes, relanzar) = (&self.panes, &self.relanzar);
            candidatos(id, m, avances, panes, relanzar, &mut self.sitios, ahora)
        }

        /// Lo que se leyó.
        fn lee(
            &self,
            mandos: &[(String, Mando)],
            planes: &[Plan],
            elegidos: impl IntoIterator<Item = (String, Eleccion)>,
        ) -> Avances {
            let mut planes = planes.to_vec();
            entregar(mandos, &mut planes);
            Avances {
                planes,
                mandos: mandos.to_vec(),
                elegidos: elegidos.into_iter().collect(),
                nombres: self.nombres.clone(),
                ..Avances::default()
            }
        }

        /// El mando «kiosko», `m`, con `elegido` ya elegido.
        fn lee_uno(&self, m: &Mando, elegido: Option<A>) -> Avances {
            let elegido = elegido.map(|a| elige("kiosko", a));
            self.lee(&[de("kiosko", m.clone())], &[], elegido)
        }

        /// Lo que hace, en el segundo 950, un clic en `a` del tablero de `m`.
        fn clic(
            &mut self,
            m: &Mando,
            a: &str,
            elegido: Option<A>,
        ) -> Option<(String, Eleccion, Option<FromPlugin>)> {
            let avances = self.lee_uno(m, elegido);
            let (panes, relanzar) = (&self.panes, &self.relanzar);
            let button = format!("relevo:kiosko:{a}");
            clic(&button, &avances, panes, relanzar, &mut self.sitios, 950)
        }

        /// A quién le toca la oferta de `m`, si ya venció.
        fn vencido(&mut self, m: &Mando, elegido: Option<A>) -> Option<A> {
            let avances = self.lee_uno(m, elegido);
            let (panes, relanzar) = (&self.panes, &self.relanzar);
            let sitios = &mut self.sitios;
            let e = vencido("kiosko", m, &avances, panes, relanzar, sitios, 950)?;
            assert_eq!((e.desde, e.at), (900, 950));
            Some(e.a)
        }
    }

    fn a_los(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// Lo de dentro que se leyó con `avances`: sin sesiones, nadie.
    fn vacio(avances: &Avances) -> Dentro<'_> {
        let a = avances;
        Dentro::new(
            &a.sesiones,
            &a.planes,
            &a.tokens,
            &a.metas,
            &a.nombres,
            "es",
            950,
        )
    }

    /// El de la sesión `s-ana`, que se ofrece desde el segundo 900.
    fn mando(root: &Path, plans: &[&str]) -> Mando {
        Mando {
            title: "Kiosko".into(),
            root: root.into(),
            session: "s-ana".into(),
            antes: Vec::new(),
            plans: plans.iter().map(|p| p.to_string()).collect(),
            started: 100,
            updated: 900,
            tomado: None,
            relevo: Some(Relevo {
                traspaso: "/r/kiosko.md".into(),
                desde: 900,
                vencido: false,
            }),
        }
    }

    /// La elección de `a` en la oferta que empezó en el segundo 900, en ese mismo.
    fn elige(id: &str, a: A) -> (String, Eleccion) {
        let e = Eleccion {
            desde: 900,
            a,
            at: 900,
        };
        (id.into(), e)
    }

    fn de(id: &str, m: Mando) -> (String, Mando) {
        (id.into(), m)
    }

    /// El plan `name` del archivo `archivo`, que dirige `session`, con `hechas` tareas de 8; la que sigue corre.
    fn plan(archivo: &str, name: &str, session: &str, hechas: u32) -> Plan {
        Plan {
            id: format!("tsuba:{archivo}/{name}"),
            updated: a_los(600),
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
                        n if n <= hechas => Estado::Approved,
                        n if n == hechas + 1 => Estado::Implementing,
                        _ => Estado::Pending,
                    },
                    started: None,
                    finished: None,
                    note: String::new(),
                })
                .collect(),
        }
    }

    fn ids(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn the_board_goes_to_the_one_in_command() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, Some(0.82));
        mesa.claude("1-2", "s-beto", obra, Some(0.1));
        let planes = [plan("uno", "Uno", "s-ana", 3)];
        let mut m = mando(obra, &["uno"]);
        m.relevo = None;
        let antes = mesa.tableros(&[de("kiosko", m.clone())], &planes);
        let card = TaishoCard {
            id: "kiosko".into(),
            title: "Kiosko".into(),
            started: 100,
            taken: None,
            ctx: Some(0.82),
            stuck: None,
            plans: vec![TaishoPlan {
                id: "tsuba:uno/Uno".into(),
                name: "Uno".into(),
                done: 3,
                total: 8,
                current: Some(PlanTask {
                    n: 4,
                    title: "tarea 4".into(),
                    started: None,
                }),
                stage: Some(Stage::Building),
                next: Some("tarea 5".into()),
                last: Some(PlanDone {
                    title: "tarea 3".into(),
                    secs: None,
                    failed: false,
                }),
                updated: 600,
                agent: Some("1-1".into()),
                stuck: None,
                ..Default::default()
            }],
            relief: None,
        };
        assert_eq!(antes, BTreeMap::from([("1-1".to_owned(), card.clone())]));

        // Beto toma el mando. El avance todavía dice la sesión de ana, que ya no lo lleva.
        m.session = "s-beto".into();
        m.antes = vec!["s-ana".into()];
        m.tomado = Some(950);
        let ahora = mesa.tableros(&[de("kiosko", m)], &planes);
        let suya = TaishoCard {
            taken: Some(950),
            ctx: Some(0.1),
            plans: vec![TaishoPlan {
                agent: Some("1-2".into()),
                ..card.plans[0].clone()
            }],
            ..card
        };
        assert_eq!(ahora, BTreeMap::from([("1-2".to_owned(), suya.clone())]));
        assert_eq!(
            cambios(&antes, &ahora),
            [
                FromPlugin::TaishoCard {
                    pane: "1-1".into(),
                    card: None,
                },
                FromPlugin::TaishoCard {
                    pane: "1-2".into(),
                    card: Some(Box::new(suya)),
                },
            ]
        );
        assert_eq!(cambios(&ahora, &ahora), []);
    }

    #[test]
    fn each_plan_says_what_it_does() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let mut dice = |estados: &[Estado]| {
            let mut p = plan("uno", "Uno", "s-ana", 0);
            p.tasks.truncate(estados.len());
            for (t, e) in p.tasks.iter_mut().zip(estados) {
                t.state = *e;
            }
            // La primera se aprobó al último.
            (p.tasks[0].started, p.tasks[0].finished) = (Some(a_los(100)), Some(a_los(400)));
            let m = de("kiosko", mando(obra, &["uno"]));
            let t = mesa.tableros(&[m], &[p]).remove("1-1").unwrap();
            let p = t.plans[0].clone();
            let last = p.last.map(|l| (l.title, l.secs));
            let cambio = p.updated;
            ((p.current.map(|c| c.n), p.stage, p.next, last), cambio)
        };
        use Estado::{Approved, Blocked, Fixing, Pending, Reviewing};
        let t = |n: u32| format!("tarea {n}");
        assert_eq!(
            dice(&[Approved, Approved, Reviewing, Pending, Pending]).0,
            (
                Some(3),
                Some(Stage::Reviewing),
                Some(t(4)),
                Some((t(1), Some(300)))
            )
        );
        assert_eq!(
            dice(&[Pending, Fixing]).0,
            (Some(2), Some(Stage::Fixing), Some(t(1)), None)
        );
        // La detenida la cuenta su nota.
        let (detenida, cambio) = dice(&[Pending, Blocked]);
        assert_eq!(detenida, (Some(2), None, Some(t(1)), None));
        assert_eq!(cambio, 600);
        // Uno que acabó dice cuándo terminó, aunque su archivo cambiara después.
        let acabo = (None, None, None, Some((t(1), Some(300))));
        assert_eq!(dice(&[Approved]), (acabo, 400));
    }

    #[test]
    fn the_newest_command_wins_its_pane() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let planes = [plan("uno", "Uno", "s-ana", 3)];
        let nuevo = mando(obra, &["uno"]);
        let mut viejo = nuevo.clone();
        viejo.updated -= 1;
        for mandos in [
            [de("a", viejo.clone()), de("b", nuevo.clone())],
            [de("b", nuevo), de("c", viejo)],
        ] {
            let t = mesa.tableros(&mandos, &planes);
            assert_eq!(t["1-1"].id, "b");
        }
        // La shell volvió al primer plano: en ese panel ya no manda nadie.
        let m = mando(obra, &[]);
        mesa.dice(ToPlugin::Foreground {
            pane: "1-1".into(),
            program: None,
        });
        assert!(mesa.tableros(&[de("a", m)], &[]).is_empty());
    }

    #[test]
    fn an_empty_mando_does_not_hide_one_with_plans() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let planes = [plan("uno", "Uno", "s-ana", 3)];
        let mut sin_planes = mando(obra, &[]);
        sin_planes.relevo = None;
        let mut con_planes = Mando {
            plans: vec!["uno".into()],
            ..sin_planes.clone()
        };
        con_planes.updated -= 1;
        for mandos in [
            [de("a", con_planes.clone()), de("b", sin_planes.clone())],
            [de("b", sin_planes.clone()), de("a", con_planes)],
        ] {
            let t = mesa.tableros(&mandos, &planes);
            assert_eq!(t["1-1"].id, "a");
        }
        // Solo en su panel, el vacío sí sale.
        let t = mesa.tableros(&[de("b", sin_planes)], &planes);
        assert_eq!(t["1-1"].id, "b");
    }

    #[test]
    fn the_one_offering_the_relevo_is_not_hidden() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let planes = [plan("uno", "Uno", "s-ana", 3)];
        // El que ofrece no tiene planes y cambió antes; aun así su oferta se ve.
        let mut ofrece = mando(obra, &[]);
        ofrece.updated -= 1;
        let mut con_planes = mando(obra, &["uno"]);
        con_planes.relevo = None;
        for mandos in [
            [de("a", con_planes.clone()), de("b", ofrece.clone())],
            [de("b", ofrece), de("a", con_planes)],
        ] {
            let t = mesa.tableros(&mandos, &planes);
            assert_eq!(t["1-1"].id, "b");
            assert!(t["1-1"].relief.is_some());
        }
    }

    #[test]
    fn plans_keep_the_order_of_the_command() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let mut de_raccoon = plan("dos", "De Raccoon", "s-ana", 1);
        de_raccoon.id = "raccoon:dos/De Raccoon".into();
        // Un archivo con dos planes, uno de otro mando y uno de Raccoon que se llama igual.
        let planes = [
            plan("dos", "Dos A", "s-ana", 1),
            plan("dos", "Dos B", "s-ana", 2),
            plan("tres", "Tres", "s-ana", 1),
            plan("uno", "Uno", "s-ana", 1),
            de_raccoon,
        ];
        let t = mesa.tableros(&[de("kiosko", mando(obra, &["uno", "dos"]))], &planes);
        let nombres: Vec<_> = t["1-1"].plans.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(nombres, ["Uno", "Dos A", "Dos B"]);
    }

    #[test]
    fn a_plan_without_a_file_has_no_total() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let t = mesa.tableros(&[de("kiosko", mando(obra, &["2026-12-12-recibos"]))], &[]);
        assert_eq!(
            t["1-1"].plans,
            [TaishoPlan {
                id: "2026-12-12-recibos".into(),
                name: "2026-12-12-recibos".into(),
                done: 0,
                total: 0,
                current: None,
                stage: None,
                next: None,
                last: None,
                updated: 0,
                agent: None,
                stuck: None,
                ..Default::default()
            }]
        );
    }

    #[test]
    fn renglones_carry_the_plan_id() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let planes = [
            plan("dos", "Dos A", "s-ana", 1),
            plan("dos", "Dos B", "s-ana", 2),
            plan("uno", "Uno", "s-ana", 1),
        ];
        let m = mando(obra, &["uno", "dos", "tres"]);
        let t = mesa.tableros(&[de("kiosko", m)], &planes);
        let ids: Vec<_> = t["1-1"].plans.iter().map(|p| p.id.as_str()).collect();
        // El que no tiene archivo lleva el suyo del mando.
        assert_eq!(
            ids,
            [
                "tsuba:uno/Uno",
                "tsuba:dos/Dos A",
                "tsuba:dos/Dos B",
                "tres"
            ]
        );
    }

    /// Los ids de los renglones del tablero de `1-1` con el mando `orden` y esos planes.
    fn orden_del_tablero(orden: &[&str], planes: &[Plan]) -> Vec<String> {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        let t = mesa.tableros(&[de("kiosko", mando(obra, orden))], planes);
        t["1-1"].plans.iter().map(|p| p.id.clone()).collect()
    }

    #[test]
    fn the_plans_that_go_on_come_first() {
        let planes = [
            plan("a", "A", "s-ana", 8),
            plan("b", "B", "s-ana", 8),
            plan("c", "C", "s-ana", 3),
        ];
        let ids = orden_del_tablero(&["a", "b", "c"], &planes);
        assert_eq!(ids, ["tsuba:c/C", "tsuba:a/A", "tsuba:b/B"]);
    }

    #[test]
    fn each_group_keeps_the_order_of_the_command() {
        let planes = [
            plan("uno", "Uno", "s-ana", 8),
            plan("dos", "Dos", "s-ana", 2),
            plan("tres", "Tres", "s-ana", 8),
            plan("cuatro", "Cuatro", "s-ana", 5),
        ];
        let ids = orden_del_tablero(&["uno", "dos", "tres", "cuatro"], &planes);
        assert_eq!(
            ids,
            [
                "tsuba:dos/Dos",
                "tsuba:cuatro/Cuatro",
                "tsuba:uno/Uno",
                "tsuba:tres/Tres"
            ]
        );
    }

    #[test]
    fn a_plan_without_a_file_goes_with_the_ones_that_go_on() {
        let planes = [plan("uno", "Uno", "s-ana", 8)];
        let ids = orden_del_tablero(&["uno", "sin-archivo"], &planes);
        assert_eq!(ids, ["sin-archivo", "tsuba:uno/Uno"]);
    }

    #[test]
    fn a_full_board_is_trimmed_to_one_line() {
        use crate::cuadrilla::HILO_TARJETA;
        use crate::dentro::{Mensaje, Sesion};

        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        // Ocho planes, cada uno con su sesión en su panel, que se dice HILO_TARJETA mensajes de 4 KB de comillas.
        let mut planes = Vec::new();
        let mut sesiones = BTreeMap::new();
        for i in 0..8 {
            let session = format!("s-{i}");
            mesa.claude(&format!("2-{i}"), &session, obra, None);
            planes.push(plan(&format!("p{i}"), "Plan", &session, 1));
            let hilo = (1..=HILO_TARJETA as u64)
                .map(|seq| Mensaje {
                    seq,
                    at: 900 + seq,
                    texto: "\"".repeat(tsuba_plugin::MAX_MSG),
                    ..Mensaje::default()
                })
                .collect();
            let s = Sesion {
                hilo,
                ..Sesion::nueva(&session, 900)
            };
            sesiones.insert(session, s);
        }
        let ids: Vec<String> = (0..8).map(|i| format!("p{i}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut m = mando(obra, &ids);
        m.relevo = None;
        let avances = Avances {
            sesiones,
            ..mesa.lee(&[de("kiosko", m)], &planes, [])
        };
        let dentro = vacio(&avances);
        let (panes, relanzar) = (&mesa.panes, &mesa.relanzar);
        let t = tarjetas(&avances, panes, relanzar, &mut mesa.sitios, 950, &dentro);
        let card = t["1-1"].clone();
        assert_eq!(card.plans.len(), 8);
        assert!(
            card.plans
                .iter()
                .all(|p| p.agents.len() == 1 && !p.thread.is_empty())
        );
        // Sin recortar no cabría: ocho hilos de 12 mensajes de 8 KB en JSON.
        assert!(card.plans.iter().any(|p| p.thread.len() < HILO_TARJETA));
        let linea = tsuba_plugin::encode(&FromPlugin::TaishoCard {
            pane: "1-1".into(),
            card: Some(Box::new(card)),
        });
        assert!(linea.len() <= TOPE_TARJETA, "{}", linea.len());
    }

    #[test]
    fn a_command_keeps_its_old_plans() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        // Terminó hace tres días.
        let mut p = plan("uno", "Uno", "s-ana", 8);
        p.viejo = true;
        let t = mesa.tableros(&[de("kiosko", mando(obra, &["uno"]))], &[p]);
        let uno = &t["1-1"].plans[0];
        assert_eq!((uno.done, uno.total, &uno.current), (8, 8, &None));
    }

    #[test]
    fn each_plan_says_why_it_waits() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        mesa.claude("1-2", "s-beto", obra, None);
        mesa.estado("1-2", RunState::Blocked);
        let mut con_nota = plan("uno", "Uno", "s-ana", 3);
        con_nota.tasks[3].state = Estado::Blocked;
        con_nota.tasks[3].note = "¿con IVA?".into();
        // El otro lo corre otra sesión.
        let planes = [con_nota, plan("dos", "Dos", "s-beto", 1)];
        let t = mesa.tableros(&[de("kiosko", mando(obra, &["uno", "dos"]))], &planes);
        let dice: Vec<_> = t["1-1"]
            .plans
            .iter()
            .map(|p| (p.agent.as_deref(), p.stuck.clone()))
            .collect();
        let nota = Stuck::Note {
            text: "¿con IVA?".into(),
        };
        let pregunta = Stuck::Waiting {
            kind: BlockedKind::Question,
            since: 700,
        };
        assert_eq!(
            dice,
            [(Some("1-1"), Some(nota)), (Some("1-2"), Some(pregunta))]
        );
        assert_eq!(t["1-1"].stuck, None, "quien espera es el otro");
    }

    #[test]
    fn what_the_taisho_waits_for_is_not_of_its_plans() {
        let obra = Path::new("/r/kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", obra, None);
        mesa.claude("1-2", "s-beto", obra, None);
        mesa.estado("1-1", RunState::Blocked);
        mesa.estado("1-2", RunState::Blocked);
        let espera = Some(Stuck::Waiting {
            kind: BlockedKind::Question,
            since: 700,
        });
        // Uno que corre él, otro suyo con su tarea detenida, uno que le entregaron y el de otro agente.
        let mut con_nota = plan("dos", "Dos", "s-ana", 3);
        con_nota.tasks[3].state = Estado::Blocked;
        con_nota.tasks[3].note = "¿con IVA?".into();
        let nota = Some(Stuck::Note {
            text: "¿con IVA?".into(),
        });
        let planes = [
            plan("uno", "Uno", "s-ana", 3),
            con_nota,
            plan("tres", "Tres", "s-eva", 3),
            plan("cuatro", "Cuatro", "s-beto", 3),
        ];
        let mut m = mando(obra, &["uno", "dos", "tres", "cuatro"]);
        m.antes = vec!["s-eva".into()];
        let t = &mesa.tableros(&[de("kiosko", m)], &planes)["1-1"];
        let dice: Vec<_> = t
            .plans
            .iter()
            .map(|p| (p.agent.as_deref(), p.stuck.clone()))
            .collect();
        let suyo = Some("1-1");
        assert_eq!(
            dice,
            [
                (suyo, None),
                (suyo, nota),
                (suyo, None),
                (Some("1-2"), espera.clone())
            ]
        );
        assert_eq!(t.stuck, espera);
        // Aunque no corra ninguno; y si ya no espera, nada.
        let m = mando(obra, &["cuatro"]);
        let t = mesa.tableros(&[de("kiosko", m.clone())], &planes);
        assert_eq!(t["1-1"].stuck, espera);
        mesa.estado("1-1", RunState::Working);
        let t = mesa.tableros(&[de("kiosko", m)], &planes);
        assert_eq!(t["1-1"].stuck, None);
    }

    #[test]
    fn the_freest_goes_first() {
        let casa = Casa::new("orden");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.82));
        mesa.claude("1-2", "s-beto", &obra, Some(0.38));
        mesa.claude("1-3", "s-caro", &obra, Some(0.05));
        mesa.claude("1-4", "s-dani", &obra, Some(0.12));
        mesa.estado("1-2", RunState::Done);
        mesa.estado("1-3", RunState::Working);
        mesa.nombres = BTreeMap::from([("s-dani".to_owned(), "recibos".to_owned())]);
        let m = mando(&obra, &[]);
        let dice: Vec<_> = mesa
            .ofrece(&m)
            .into_iter()
            .map(|c| (c.id, c.name, (c.free * 100.0).round() as u32, c.busy))
            .collect();
        let va = |id: &str, name: &str, free, busy| (id.to_owned(), name.to_owned(), free, busy);
        assert_eq!(
            dice,
            [
                va("s-dani", "recibos", 88, false),
                va("s-beto", "kiosko-api", 62, false),
                va("s-caro", "kiosko-api", 95, true),
            ]
        );
        // El tablero ofrece lo mismo, en ese orden. Sin relevo, nada.
        let t = mesa.tableros(&[de("kiosko", m.clone())], &[]);
        let relief = t["1-1"].relief.as_ref().unwrap();
        assert_eq!(ids(&relief.choices), ["s-dani", "s-beto", "s-caro"]);
        assert_eq!(relief.chosen, None);
        let sin = Mando { relevo: None, ..m };
        assert_eq!(mesa.tableros(&[de("kiosko", sin)], &[])["1-1"].relief, None);
        // Quien espera algo tampoco está libre, ni uno con un permiso en su panel.
        mesa.estado("1-4", RunState::Blocked);
        let espera = crate::estado::Waiting {
            at: a_los(800),
            raccoon: false,
        };
        mesa.panes.asking("1-2", Some(espera), a_los(800));
        let choices = mesa.ofrece(&mando(&obra, &[]));
        assert!(choices.iter().all(|c| c.busy), "{choices:?}");
    }

    #[test]
    fn only_agents_of_the_same_project() {
        let casa = Casa::new("proyecto");
        let obra = casa.repo("kiosko-api");
        let arbol = casa.worktree("kiosko-api", "kiosko-api-recibos");
        let otro = casa.repo("kiosko-web");
        let suelta = casa.carpeta("notas");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-src", &obra.join("src"), Some(0.1));
        mesa.claude("1-3", "s-arbol", &arbol, Some(0.2));
        mesa.claude("1-4", "s-otro", &otro, Some(0.0));
        mesa.claude("1-5", "s-suelta", &suelta, Some(0.0));
        // Recién abierto: todavía no se sabe su contexto.
        mesa.claude("1-6", "s-nueva", &obra, None);
        mesa.dice(ToPlugin::PaneOpened {
            pane: "1-7".into(),
            cwd: Some(obra.clone()),
        });
        mesa.dice(ToPlugin::Foreground {
            pane: "1-7".into(),
            program: Some("codex".into()),
        });
        let m = mando(&obra, &[]);
        assert_eq!(ids(&mesa.ofrece(&m)), ["s-src", "s-arbol"]);
        // Si quien manda está en el worktree, lo mismo.
        assert_eq!(ids(&mesa.ofrece(&mando(&arbol, &[]))), ["s-src", "s-arbol"]);
        // La misma sesión en dos paneles es una, ocupada si lo está en alguno.
        mesa.claude("1-8", "s-src", &obra, Some(0.1));
        mesa.estado("1-8", RunState::Working);
        let choices = mesa.ofrece(&m);
        assert_eq!(ids(&choices), ["s-arbol", "s-src"]);
        assert!(choices[1].busy);
    }

    #[test]
    fn without_git_the_folder_decides() {
        let casa = Casa::new("sin-git");
        let obra = casa.carpeta("kiosko");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-misma", &obra, Some(0.1));
        mesa.claude("1-3", "s-dentro", &casa.carpeta("kiosko/notas"), Some(0.2));
        mesa.claude("1-4", "s-arriba", &casa.0, Some(0.0));
        mesa.claude("1-5", "s-parecida", &casa.carpeta("kioskos"), Some(0.0));
        let m = mando(&obra, &[]);
        assert_eq!(ids(&mesa.ofrece(&m)), ["s-misma", "s-dentro"]);
    }

    #[test]
    fn git_is_read_once_per_offer() {
        let casa = Casa::new("una-vez");
        let obra = casa.repo("kiosko-api");
        let arbol = casa.worktree("kiosko-api", "kiosko-api-recibos");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &arbol, Some(0.1));
        let mut m = mando(&obra, &[]);
        let ofrece = |mesa: &mut Mesa, m: &Mando| {
            let t = mesa.tableros(&[de("kiosko", m.clone())], &[]);
            t["1-1"].relief.as_ref().map(|r| r.choices.len())
        };
        assert_eq!(ofrece(&mut mesa, &m), Some(1));
        fs::remove_file(arbol.join(".git")).unwrap();
        assert_eq!(ofrece(&mut mesa, &m), Some(1), "ya se había leído");
        m.relevo.as_mut().unwrap().desde += 60;
        assert_eq!(ofrece(&mut mesa, &m), Some(0), "otra oferta, otra lectura");
        m.relevo = None;
        assert_eq!(ofrece(&mut mesa, &m), None);
        assert!(mesa.sitios.0.is_empty(), "sin oferta no se guarda nada");
    }

    #[test]
    fn an_agent_leading_a_plan_is_busy() {
        let casa = Casa::new("dirige");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        // Los dos terminaron su turno; los subagentes de uno siguen.
        for (pane, session, usado) in [("1-2", "s-a-medias", 0.1), ("1-3", "s-listo", 0.3)] {
            mesa.claude(pane, session, &obra, Some(usado));
            mesa.estado(pane, RunState::Done);
        }
        let m = mando(&obra, &["uno"]);
        let ocupado = |choices: Vec<Choice>, id: &str| {
            let c = choices.into_iter().find(|c| c.id == id);
            c.unwrap().busy
        };
        let mut a_medias = plan("dos", "Dos", "s-a-medias", 3);
        let planes = [a_medias.clone(), plan("tres", "Tres", "s-listo", 8)];
        let choices = mesa.ofrece_con(&m, &[], &planes);
        assert_eq!(ids(&choices), ["s-listo", "s-a-medias"]);
        assert!(!choices[0].busy && choices[1].busy, "{choices:?}");
        // Sin cambios en un día ya no cuenta.
        a_medias.viejo = true;
        let choices = mesa.ofrece_con(&m, &[], &[a_medias]);
        assert!(!ocupado(choices, "s-a-medias"));
        // Quien dirige otro mando tampoco está libre, si le falta algún plan. Uno sin avisos, o sin tareas, sigue.
        let mut sin_tareas = plan("vacio", "Vacío", "s-otra", 0);
        sin_tareas.tasks.clear();
        let planes = [
            plan("hecho", "Hecho", "s-otra", 8),
            plan("sigue", "Sigue", "s-otra", 3),
            sin_tareas,
        ];
        for (plans, esta_ocupado) in [
            (&["hecho"][..], false),
            (&["hecho", "sigue"], true),
            (&["hecho", "sin-archivo"], true),
            (&["hecho", "vacio"], true),
        ] {
            let mut otro = mando(&obra, plans);
            otro.session = "s-listo".into();
            let choices = mesa.ofrece_con(&m, &[de("otro", otro)], &planes);
            assert_eq!(ocupado(choices, "s-listo"), esta_ocupado, "{plans:?}");
        }
        // Pero el plan que entregó con el mando ya no es suyo, aunque el avance lo siga diciendo.
        let mut m = m;
        m.antes = vec!["s-listo".into()];
        let entregado = plan("uno", "Uno", "s-listo", 2);
        let choices = mesa.ofrece_con(&m, &[], std::slice::from_ref(&entregado));
        assert!(!ocupado(choices, "s-listo"));
    }

    #[test]
    fn a_chosen_agent_is_busy_for_other_commands() {
        let casa = Casa::new("elegido-en-otro");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &obra, Some(0.1));
        let m = mando(&obra, &[]);
        let mut otro = m.clone();
        otro.session = "s-otra".into();
        let beto = A::Agente {
            session: "s-beto".into(),
            name: None,
            dir: obra.clone(),
        };
        // Si beto está ocupado para «kiosko» en el segundo `ahora`, con la elección `e` del mando `id`.
        let mut ocupado = |otro: &Mando, (id, e): (&str, Eleccion), ahora| {
            let mandos = [de("kiosko", m.clone()), de("recibos", otro.clone())];
            let avances = mesa.lee(&mandos, &[], [(id.to_owned(), e)]);
            let choices = mesa.ofrece_a_los(ahora, &avances);
            assert_eq!(ids(&choices), ["s-beto"]);
            choices[0].busy
        };
        let e = elige("recibos", beto).1;
        assert!(ocupado(&otro, ("recibos", e.clone()), 950));
        // En su propio mando, no.
        assert!(!ocupado(&otro, ("kiosko", e.clone()), 950));
        // A los 10 minutos sin que lo tome, queda libre.
        assert!(ocupado(&otro, ("recibos", e.clone()), 1499));
        assert!(!ocupado(&otro, ("recibos", e.clone()), 1500));
        // La de otra oferta no cuenta, ni la de uno que ya no se ofrece, ni si se eligió a otro.
        let vieja = Eleccion {
            desde: 840,
            ..e.clone()
        };
        assert!(!ocupado(&otro, ("recibos", vieja), 950));
        let sin = Mando {
            relevo: None,
            ..otro.clone()
        };
        assert!(!ocupado(&sin, ("recibos", e), 950));
        assert!(!ocupado(&otro, ("recibos", elige("", A::Nuevo).1), 950));
    }

    #[test]
    fn the_board_says_who_was_chosen() {
        let casa = Casa::new("elegido");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        let mandos = [de("kiosko", mando(&obra, &[]))];
        let agente = |name: Option<&str>| A::Agente {
            session: "s-beto".into(),
            name: name.map(str::to_owned),
            dir: "/r/kiosko-web".into(),
        };
        for (a, chosen) in [
            (A::Nuevo, Some("")),
            (agente(Some("recibos")), Some("recibos")),
            // Sin nombre, o vacío, que se leería como uno nuevo: el de su carpeta.
            (agente(None), Some("kiosko-web")),
            (agente(Some("")), Some("kiosko-web")),
            (A::Nadie, None),
        ] {
            let t = mesa.con_elegido(&mandos, &[], Some(a.clone()));
            let relief = t["1-1"].relief.as_ref().unwrap();
            assert_eq!(relief.chosen.as_deref(), chosen, "{a:?}");
        }
    }

    #[test]
    fn a_new_agent_opens_a_tab_with_the_command() {
        let m = mando(Path::new("/Users/ana/Sites/kiosko-api"), &[]);
        let (id, e, abre) = Mesa::default().clic(&m, "nuevo", None).unwrap();
        assert_eq!(id, "kiosko");
        let nuevo = Eleccion {
            desde: 900,
            a: A::Nuevo,
            at: 950,
        };
        assert_eq!(e, nuevo);
        assert_eq!(
            abre,
            Some(FromPlugin::OpenTab {
                cwd: Some(m.root.clone()),
                text: Some(comando("kiosko", Path::new("/r/kiosko.md"))),
            })
        );
    }

    #[test]
    fn the_command_survives_odd_paths() {
        assert_eq!(
            comando("kiosko", Path::new("/a b/l'$x.md")),
            r#"claude 'Toma el mando kiosko con el skill tsuba:taisho. Traspaso: /a b/l'\''$x.md'"#
        );
    }

    #[test]
    fn an_open_agent_gets_no_tab() {
        let casa = Casa::new("ya-abierto");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &obra, Some(0.2));
        mesa.claude("1-3", "s-caro", &obra.join("src"), Some(0.3));
        mesa.nombres = BTreeMap::from([("s-beto".to_owned(), "recibos".to_owned())]);
        let m = mando(&obra, &[]);
        // El nombre es el de su sesión: sin uno no se inventa el de la carpeta, que SendMessage no conoce.
        for (session, name, dir) in [
            ("s-beto", Some("recibos".to_owned()), obra.clone()),
            ("s-caro", None, obra.join("src")),
        ] {
            let (_, e, abre) = mesa.clic(&m, session, None).unwrap();
            let a = A::Agente {
                session: session.into(),
                name,
                dir,
            };
            assert_eq!((e.a, abre), (a, None));
        }
    }

    #[test]
    fn a_stale_choice_is_ignored() {
        let casa = Casa::new("clic-viejo");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &obra, Some(0.2));
        mesa.claude("1-3", "s-caro", &obra, Some(0.2));
        let m = mando(&obra, &[]);
        assert!(mesa.clic(&m, "s-beto", None).is_some());
        // Se puso a trabajar, y el otro se cerró.
        mesa.estado("1-2", RunState::Working);
        mesa.dice(ToPlugin::PaneClosed { pane: "1-3".into() });
        for session in ["s-beto", "s-caro", "s-nadie", "s-ana", ""] {
            assert_eq!(mesa.clic(&m, session, None), None, "{session}");
        }
        // Ya no se ofrece, o no es un mando que se vea.
        let avances = mesa.lee_uno(&m, None);
        for button in ["relevo:otro:nuevo", "relevo:kiosko", "kiosko:nuevo", ""] {
            let (panes, relanzar) = (&mesa.panes, &mesa.relanzar);
            let hace = clic(button, &avances, panes, relanzar, &mut mesa.sitios, 950);
            assert_eq!(hace, None, "{button}");
        }
        let sin = Mando { relevo: None, ..m };
        assert_eq!(mesa.clic(&sin, "nuevo", None), None);
    }

    #[test]
    fn a_second_click_does_nothing() {
        let casa = Casa::new("otro-clic");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-2", "s-beto", &obra, Some(0.2));
        let m = mando(&obra, &[]);
        let beto = mesa.clic(&m, "s-beto", None).unwrap().1.a;
        for ya in [A::Nuevo, beto] {
            assert_eq!(mesa.clic(&m, "nuevo", Some(ya.clone())), None);
            assert_eq!(mesa.clic(&m, "s-beto", Some(ya)), None);
        }
    }

    #[test]
    fn a_click_after_nobody_still_counts() {
        let casa = Casa::new("tras-nadie");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-2", "s-beto", &obra, Some(0.9));
        let m = mando(&obra, &[]);
        for a in ["nuevo", "s-beto"] {
            assert!(mesa.clic(&m, a, Some(A::Nadie)).is_some(), "{a}");
        }
    }

    #[test]
    fn a_choice_nobody_took_stops_counting_on_its_board() {
        let casa = Casa::new("no-lo-tomo");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &obra, Some(0.2));
        let mut m = mando(&obra, &[]);
        m.relevo.as_mut().unwrap().vencido = true;
        let beto = A::Agente {
            session: "s-beto".into(),
            name: None,
            dir: obra.clone(),
        };
        for a in [A::Nuevo, beto] {
            // Se eligió en el segundo 900.
            let avances = mesa.lee_uno(&m, Some(a));
            let (panes, relanzar) = (&mesa.panes, &mesa.relanzar);
            let sitios = &mut mesa.sitios;
            let dentro = vacio(&avances);
            let mut en = |ahora| {
                let t = tarjetas(&avances, panes, relanzar, sitios, ahora, &dentro);
                let boton = "relevo:kiosko:s-beto";
                let hace = clic(boton, &avances, panes, relanzar, sitios, ahora);
                let solo = vencido("kiosko", &m, &avances, panes, relanzar, sitios, ahora);
                assert_eq!(solo, None, "otra vez por esa oferta, solo la persona");
                let relief = t["1-1"].relief.clone().unwrap();
                (
                    relief.chosen.is_some(),
                    hace.map(|(_, e, _)| (e.desde, e.at)),
                )
            };
            assert_eq!(en(1499), (true, None));
            // A los 10 minutos vuelve la lista, y el clic cuenta.
            assert_eq!(en(1500), (false, Some((900, 1500))));
        }
    }

    #[test]
    fn expired_goes_to_the_freest_with_half() {
        let casa = Casa::new("vencido");
        let obra = casa.repo("kiosko-api");
        let mut mesa = Mesa::default();
        mesa.claude("1-1", "s-ana", &obra, Some(0.8));
        mesa.claude("1-2", "s-beto", &obra, Some(0.45));
        mesa.claude("1-3", "s-caro", &obra, Some(0.38));
        mesa.claude("1-4", "s-dani", &obra, Some(0.05));
        mesa.estado("1-4", RunState::Working);
        let mut m = mando(&obra, &[]);
        assert_eq!(mesa.vencido(&m, None), None, "todavía no vence");
        m.relevo.as_mut().unwrap().vencido = true;
        let caro = A::Agente {
            session: "s-caro".into(),
            name: None,
            dir: obra.clone(),
        };
        assert_eq!(mesa.vencido(&m, None), Some(caro));
        // Ya contestada, aunque sea con «Nadie», no se repite.
        for ya in [A::Nuevo, A::Nadie] {
            assert_eq!(mesa.vencido(&m, Some(ya)), None);
        }
        // El mejor de los libres no llega a la mitad.
        mesa.claude("1-2", "s-beto", &obra, Some(0.6));
        mesa.claude("1-3", "s-caro", &obra, Some(0.51));
        assert_eq!(mesa.vencido(&m, None), Some(A::Nadie));
        // Justo la mitad alcanza.
        mesa.claude("1-3", "s-caro", &obra, Some(0.5));
        assert!(matches!(mesa.vencido(&m, None), Some(A::Agente { .. })));
        // Quien manda ya no está en un panel de esta app: no le toca a este plugin.
        mesa.dice(ToPlugin::PaneClosed { pane: "1-1".into() });
        assert_eq!(mesa.vencido(&m, None), None);
    }

    #[test]
    fn names_come_from_claude_sessions() {
        let casa = Casa::new("nombres");
        let dir = casa.carpeta("sessions");
        let largo = "á".repeat(MAX_TEXTO + 50);
        for (archivo, texto) in [
            (
                "1.json",
                r#"{"pid":1,"sessionId":"s-1","name":"caja\n nueva"}"#.to_owned(),
            ),
            ("2.json", r#"{"sessionId":"s-2"}"#.into()),
            ("3.json", r#"{"sessionId":"s-3","name":" "}"#.into()),
            ("4.json", r#"{"sessionId":"s-4","na"#.into()),
            ("5.json", r#"{"sessionId":"s-5","name":7}"#.into()),
            (
                "6.json",
                format!(r#"{{"sessionId":"s-6","name":"{largo}"}}"#),
            ),
            ("7.key", r#"{"sessionId":"s-7","name":"no es json"}"#.into()),
            (
                "8.json",
                format!(
                    r#"{{"sessionId":"s-8","name":"enorme","x":"{}"}}"#,
                    "a".repeat(MAX_FILE as usize)
                ),
            ),
        ] {
            fs::write(dir.join(archivo), texto).unwrap();
        }
        let n = nombres(&casa.0);
        assert_eq!(n.keys().collect::<Vec<_>>(), ["s-1", "s-6"]);
        assert_eq!(n["s-1"], "caja nueva");
        assert_eq!(n["s-6"].chars().count(), MAX_TEXTO);
        assert!(nombres(&casa.0.join("no-existe")).is_empty());
    }
}
