//! El avance de los planes que corre un agente (docs/plugins.md, «El avance de un plan»). Cada orquestación es un
//! archivo JSON con sus planes y sus tareas, con la forma del contrato de Raccoon (`docs/avance-contrato.md` en su repo).
//! Se leen los de Tsuba y los de Raccoon; en los de Raccoon nunca se escribe.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tsuba_plugin::{
    BlockedKind, FromPlugin, PaneRef, PlanCard, PlanDone, PlanTask, RunState, Stuck,
};

use crate::cuadrilla::{Dentro, TOPE_TARJETA, recortar_plan};
use crate::estado::{Agent, Panes};
use crate::lineas::{Relaunches, read_upto};
use crate::transcripcion::{one_line, parse_time};

/// Los avances de Tsuba, dentro de su carpeta de estado.
pub const DIR: &str = "avance";

/// Lo que va antes en el id de sus planes.
const TSUBA: &str = "tsuba";

/// Los de Raccoon, desde la casa. A los segundos de terminar, mueve el archivo de un plan a `archivo/`.
const RACCOON: &str = ".local/state/raccoon/progress";
const ARCHIVO: &str = ".local/state/raccoon/progress/archivo";

/// Un plan sin cambios desde hace más que esto no se ve. Ni un mando, si sus planes tampoco cambiaron (taisho.rs).
pub const VIDA: Duration = Duration::from_secs(24 * 60 * 60);

/// Lo que se lee de cada archivo: lo escribe otro proceso.
pub const MAX_FILE: u64 = 1 << 20;
pub const MAX_PLANES: usize = 16;
const MAX_TAREAS: usize = 64;
pub const MAX_TEXTO: usize = 200;

/// En qué va una tarea. Uno que no se conoce no tira la tarea.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    Pending,
    Implementing,
    Reviewing,
    Fixing,
    Approved,
    Blocked,
    Desconocido,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tarea {
    pub n: u32,
    pub title: String,
    pub state: Estado,
    pub started: Option<SystemTime>,
    pub finished: Option<SystemTime>,
    pub note: String,
}

impl From<&Tarea> for PlanTask {
    fn from(t: &Tarea) -> PlanTask {
        PlanTask {
            n: t.n,
            title: t.title.clone(),
            started: t.started.map(epoca),
        }
    }
}

impl From<&Tarea> for PlanDone {
    fn from(t: &Tarea) -> PlanDone {
        PlanDone {
            title: t.title.clone(),
            secs: t
                .started
                .zip(t.finished)
                .and_then(|(de, a)| Some(a.duration_since(de).ok()?.as_secs())),
            failed: t.state == Estado::Fixing,
        }
    }
}

/// Un plan de un archivo, con lo que el archivo dice de todos los suyos (`updated` y `session`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// De qué carpeta y archivo es, y su nombre: `tsuba:2026-12-12-github/GitHub, nativo`. Con el nombre y no su lugar,
    /// un plan que se agregue antes no toma el id de otro. El segundo con el mismo nombre lleva al final «#2».
    pub id: String,
    /// Cuándo cambió por última vez.
    pub updated: SystemTime,
    /// Lleva más de 24 h sin cambios: solo sale en el tablero de su mando.
    pub viejo: bool,
    /// La sesión de Claude Code que lo dirige.
    pub session: Option<String>,
    pub name: String,
    /// El de su archivo: «7», «6c».
    pub number: Option<String>,
    /// Absoluta, ya sin `~`.
    pub worktree: Option<PathBuf>,
    pub branch: String,
    pub tasks: Vec<Tarea>,
}

/// Lee las carpetas de avance cada vez que se le pide, pero de cada archivo solo si cambió.
pub struct Lector {
    /// Cada carpeta, con lo que va antes en el id de sus planes.
    carpetas: [(&'static str, PathBuf); 3],
    home: PathBuf,
    leidos: BTreeMap<PathBuf, Leido>,
}

/// Lo último que se leyó de un archivo.
struct Leido {
    /// Su fecha y su tamaño.
    sello: (SystemTime, u64),
    planes: Vec<Plan>,
}

impl Lector {
    pub fn new(state_dir: &Path, home: &Path) -> Lector {
        Lector {
            carpetas: [
                (TSUBA, state_dir.join(DIR)),
                ("raccoon", home.join(RACCOON)),
                ("raccoon", home.join(ARCHIVO)),
            ],
            home: home.to_path_buf(),
            leidos: BTreeMap::new(),
        }
    }

    /// Los planes que cambiaron en las últimas 24 h, por archivo y en su orden. De un archivo que no se entiende (a
    /// medio escribir) se queda lo último bueno. Los de `siempre`, archivos de Tsuba sin su `.json`, vienen aunque lleven
    /// más: son los de un mando.
    pub fn vivos(&mut self, ahora: SystemTime, siempre: &BTreeSet<String>) -> Vec<Plan> {
        let viejo = |at: SystemTime| ahora.duration_since(at).is_ok_and(|hace| hace > VIDA);
        let mut leidos = BTreeMap::new();
        let mut planes = Vec::new();
        for (de, carpeta) in &self.carpetas {
            for (path, sello) in archivos(carpeta) {
                let de_un_mando = *de == TSUBA
                    && path
                        .file_stem()
                        .and_then(|id| id.to_str())
                        .is_some_and(|id| siempre.contains(id));
                // El `updated` nunca es más nuevo que el archivo: uno viejo no se abre. Ni uno enorme.
                if viejo(sello.0) && !de_un_mando || sello.1 > MAX_FILE {
                    continue;
                }
                let leido = match self.leidos.remove(&path) {
                    Some(antes) if antes.sello == sello => antes,
                    antes => match read_upto(&path, MAX_FILE) {
                        Some(bytes) => Leido {
                            sello,
                            planes: leer(&bytes, &path, de, sello.0, &self.home)
                                .or(antes.map(|a| a.planes))
                                .unwrap_or_default(),
                        },
                        // No se pudo abrir: con el sello de antes, o sin ninguno, se intenta otra vez.
                        None => match antes {
                            Some(antes) => antes,
                            None => continue,
                        },
                    },
                };
                planes.extend(
                    leido
                        .planes
                        .iter()
                        .filter(|p| de_un_mando || !viejo(p.updated))
                        .map(|p| Plan {
                            viejo: viejo(p.updated),
                            ..p.clone()
                        }),
                );
                leidos.insert(path, leido);
            }
        }
        self.leidos = leidos;
        planes
    }
}

/// Los `.json` de `carpeta`, por nombre, con su fecha y su tamaño.
pub fn archivos(carpeta: &Path) -> BTreeMap<PathBuf, (SystemTime, u64)> {
    let Ok(dentro) = fs::read_dir(carpeta) else {
        return BTreeMap::new();
    };
    dentro
        .filter_map(|e| {
            let path = e.ok()?.path();
            let m = fs::metadata(&path).ok()?;
            let sello = (m.modified().ok()?, m.len());
            (m.is_file() && path.extension().is_some_and(|x| x == "json")).then_some((path, sello))
        })
        .collect()
}

/// Los planes de `bytes`, lo que dice el archivo `path`, escrito en `escrito`; `None` si no es un avance. Una clave que
/// falta o trae otro tipo solo pierde ese dato.
fn leer(
    bytes: &[u8],
    path: &Path,
    de: &str,
    escrito: SystemTime,
    home: &Path,
) -> Option<Vec<Plan>> {
    let archivo = path.file_stem()?.to_str()?;
    let v: Value = serde_json::from_slice(bytes).ok()?;
    // Sin una hora, o con una que todavía no llegaba, la del archivo.
    let updated = hora(&v, "updated").map_or(escrito, |at| at.min(escrito));
    let session = Some(texto(&v, "session")).filter(|s| !s.is_empty());
    let mut veces: BTreeMap<String, u32> = BTreeMap::new();
    let planes = v
        .get("plans")?
        .as_array()?
        .iter()
        .filter(|p| p.is_object())
        .take(MAX_PLANES)
        .map(|p| {
            let name = texto(p, "name");
            let vez = veces.entry(name.clone()).or_default();
            *vez += 1;
            let mut id = format!("{de}:{archivo}/{name}");
            if *vez > 1 {
                id.push_str(&format!("#{vez}"));
            }
            Plan {
                id,
                updated,
                viejo: false,
                session: session.clone(),
                name,
                number: numero(p.get("plan").and_then(Value::as_str).unwrap_or_default()),
                worktree: p
                    .get("worktree")
                    .and_then(Value::as_str)
                    .and_then(|s| carpeta(s, home)),
                branch: texto(p, "branch"),
                tasks: tareas(p),
            }
        })
        .collect();
    Some(planes)
}

fn tareas(plan: &Value) -> Vec<Tarea> {
    plan.get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, t)| t.is_object())
        .take(MAX_TAREAS)
        .map(|(i, t)| Tarea {
            n: t.get("n")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(i as u32 + 1),
            title: texto(t, "title"),
            state: match t.get("state").and_then(Value::as_str) {
                Some("pending") => Estado::Pending,
                Some("implementing") => Estado::Implementing,
                Some("reviewing") => Estado::Reviewing,
                Some("fixing") => Estado::Fixing,
                Some("approved") => Estado::Approved,
                Some("blocked") => Estado::Blocked,
                _ => Estado::Desconocido,
            },
            started: hora(t, "started"),
            finished: hora(t, "finished"),
            note: texto(t, "note"),
        })
        .collect()
}

/// El texto de una clave, en una línea y cortado.
fn texto(v: &Value, clave: &str) -> String {
    let s = v.get(clave).and_then(Value::as_str).unwrap_or_default();
    one_line(s, MAX_TEXTO)
}

fn hora(v: &Value, clave: &str) -> Option<SystemTime> {
    parse_time(v.get(clave)?.as_str()?)
}

/// Una carpeta como la escribe el orquestador, con `~` por la casa. Una relativa no dice cuál es, y una que contiene a
/// la casa le daría el plan a cualquier agente.
fn carpeta(s: &str, home: &Path) -> Option<PathBuf> {
    let carpeta = match s.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(s),
    };
    (carpeta.is_absolute() && !home.starts_with(&carpeta)).then_some(carpeta)
}

/// El número de un plan, del nombre de su archivo: el primero de una o dos cifras, con su letra, después de la fecha
/// («2026-12-11-tsuba-v1-6c-marco-v2.md» es el «6c»).
fn numero(ruta: &str) -> Option<String> {
    let archivo = Path::new(ruta.strip_suffix(".md")?).file_name()?.to_str()?;
    let mut partes = archivo.split('-').peekable();
    // La fecha: una parte de cuatro cifras, y el mes y el día que le siguen.
    if partes.next_if(|p| p.len() == 4 && cifras(p)).is_some() {
        partes.next();
        partes.next();
    }
    partes
        .find(|p| {
            let n = p
                .strip_suffix(|c: char| c.is_ascii_lowercase())
                .unwrap_or(p);
            (1..=2).contains(&n.len()) && cifras(n)
        })
        .map(str::to_owned)
}

fn cifras(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

impl Plan {
    /// La tarea que corre: la detenida, que espera a la persona, aunque otra siga; si no, la que empezó al último, y
    /// una que se arregla solo si no corre otra.
    pub fn actual(&self) -> Option<&Tarea> {
        let orden = |t: &Tarea| match t.state {
            Estado::Blocked => Some(2),
            Estado::Implementing | Estado::Reviewing => Some(1),
            Estado::Fixing => Some(0),
            Estado::Pending | Estado::Approved | Estado::Desconocido => None,
        };
        self.tasks
            .iter()
            .filter_map(|t| Some(((orden(t)?, t.started), t)))
            .max_by_key(|(orden, _)| *orden)
            .map(|(_, t)| t)
    }

    /// Si le falta alguna tarea.
    pub fn sigue(&self) -> bool {
        self.tasks.iter().any(|t| t.state != Estado::Approved)
    }

    /// Si viene del archivo `id` de la carpeta de Tsuba.
    pub fn es_de(&self, id: &str) -> bool {
        let (de, resto) = self.id.split_once(':').unwrap_or_default();
        de == TSUBA
            && resto
                .split_once('/')
                .is_some_and(|(archivo, _)| archivo == id)
    }

    /// Si en el panel corre la sesión de Claude Code que lo dirige.
    fn dirige(&self, pane: &str, panes: &Panes, relanzar: &Relaunches) -> bool {
        let suya = self.session.as_deref();
        suya.is_some_and(|s| corre(s, pane, panes, relanzar))
    }

    /// Si el panel está en su carpeta.
    fn adentro(&self, pane: &str, panes: &Panes) -> bool {
        let carpeta = self.worktree.as_deref();
        carpeta.is_some_and(|w| panes.dir(pane).is_some_and(|dir| dir.starts_with(w)))
    }

    /// El panel de su agente: el de la sesión que lo dirige y, si no hay, el de uno que corra en su carpeta.
    pub fn agente<'a>(&self, panes: &'a Panes, relanzar: &Relaunches) -> Option<&'a PaneRef> {
        panes
            .refs()
            .find(|p| self.dirige(p, panes, relanzar))
            .or_else(|| {
                panes
                    .refs()
                    .find(|p| panes.agent(p).is_some() && self.adentro(p, panes))
            })
    }

    /// En qué anda su agente. Con el plan terminado, lo que haga ya es de otra cosa.
    fn estado(
        &self,
        agente: Option<&PaneRef>,
        panes: &Panes,
    ) -> Option<(RunState, BlockedKind, SystemTime)> {
        agente
            .and_then(|a| panes.estado(a))
            .filter(|_| self.sigue())
    }

    /// Por qué está parado: su agente espera algo o, si no, la nota de la tarea detenida.
    pub fn stuck(&self, agente: Option<&PaneRef>, panes: &Panes) -> Option<Stuck> {
        match self.estado(agente, panes) {
            Some((RunState::Blocked, kind, since)) => Some(Stuck::Waiting {
                kind,
                since: epoca(since),
            }),
            _ => self
                .actual()
                .filter(|t| t.state == Estado::Blocked)
                .map(|t| Stuck::Note {
                    text: t.note.clone(),
                }),
        }
    }

    /// La tarjeta, con el panel de su agente y quién trabaja en él por dentro, menos la sesión que lo dirige: la tarjeta
    /// es suya.
    fn tarjeta(
        &self,
        agente: Option<&PaneRef>,
        panes: &Panes,
        relanzar: &Relaunches,
        dentro: &Dentro,
    ) -> PlanCard {
        let actual = self.actual();
        let finished: Vec<PlanDone> = self
            .tasks
            .iter()
            .filter(|t| match t.state {
                Estado::Approved => true,
                Estado::Fixing => actual.is_none_or(|a| !std::ptr::eq(a, *t)),
                _ => false,
            })
            .map(PlanDone::from)
            .collect();
        let pending = self
            .tasks
            .iter()
            .filter(|t| !matches!(t.state, Estado::Approved | Estado::Fixing))
            .filter(|t| actual.is_none_or(|a| !std::ptr::eq(a, *t)))
            .map(PlanTask::from)
            .collect();
        let (agents, thread) = dentro.de(self, self.session.as_deref(), panes, relanzar);
        let mut card = PlanCard {
            id: self.id.clone(),
            number: self.number.clone(),
            name: self.name.clone(),
            branch: self.branch.clone(),
            started: self.tasks.iter().filter_map(|t| t.started).min().map(epoca),
            updated: epoca(self.updated),
            total: self.tasks.len() as u32,
            current: actual.map(PlanTask::from),
            finished,
            pending,
            agent: agente.cloned(),
            working: self
                .estado(agente, panes)
                .is_some_and(|(run, ..)| run == RunState::Working),
            stuck: self.stuck(agente, panes),
            agents,
            thread,
        };
        recortar_plan(&mut card, TOPE_TARJETA);
        card
    }
}

/// Los segundos desde la época.
pub fn epoca(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Si en el panel corre la sesión `session` de Claude Code.
pub fn corre(session: &str, pane: &str, panes: &Panes, relanzar: &Relaunches) -> bool {
    panes.agent(pane) == Some(Agent::Claude) && relanzar.session(pane) == Some(session)
}

/// La tarjeta de cada panel cuyo agente lleva un plan (`Plan::agente`): el de la sesión de Claude Code que corre en él
/// (la sabe `relanzar`) va antes que el de su carpeta. Los demás paneles de la carpeta no la tienen. De varios, el que
/// cambió después; si empatan (los de un archivo), uno al que le falte algo, el de la tarea en curso que empezó después
/// y, si no, el primero.
pub fn tarjetas(
    planes: &[Plan],
    panes: &Panes,
    relanzar: &Relaunches,
    dentro: &Dentro,
) -> BTreeMap<PaneRef, PlanCard> {
    panes
        .refs()
        .filter_map(|pane| {
            let (_, plan) = planes
                .iter()
                .enumerate()
                .filter(|(_, plan)| !plan.tasks.is_empty() && !plan.viejo)
                .filter_map(|(i, plan)| {
                    let suyo = plan.dirige(pane, panes, relanzar);
                    let sigue = plan.sigue();
                    let actual = plan.actual().map(|t| t.started);
                    (suyo || plan.agente(panes, relanzar) == Some(pane))
                        .then_some(((suyo, plan.updated, sigue, actual, Reverse(i)), plan))
                })
                .max_by_key(|(orden, _)| *orden)?;
            Some((
                pane.clone(),
                plan.tarjeta(plan.agente(panes, relanzar), panes, relanzar, dentro),
            ))
        })
        .collect()
}

/// Lo que hay que decirle a la app para pasar de las tarjetas `antes` a las de `ahora`.
pub fn cambios(
    antes: &BTreeMap<PaneRef, PlanCard>,
    ahora: &BTreeMap<PaneRef, PlanCard>,
) -> Vec<FromPlugin> {
    let quita = antes.keys().filter(|p| !ahora.contains_key(*p));
    let pone = ahora
        .iter()
        .filter(|(p, card)| antes.get(*p) != Some(*card));
    quita
        .map(|p| (p, None))
        .chain(pone.map(|(p, card)| (p, Some(Box::new(card.clone())))))
        .map(|(pane, card)| FromPlugin::PlanCard {
            pane: pane.clone(),
            card,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use tsuba_plugin::ToPlugin;

    use super::*;

    /// Una casa y una carpeta de estado propias y vacías: las pruebas corren en paralelo.
    struct Casa {
        home: PathBuf,
        estado: PathBuf,
    }

    impl Casa {
        fn new(name: &str) -> Casa {
            let home =
                std::env::temp_dir().join(format!("tsuba-avance-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&home);
            let estado = home.join(".local/state/tsuba");
            fs::create_dir_all(estado.join(DIR)).unwrap();
            fs::create_dir_all(home.join(RACCOON)).unwrap();
            Casa { home, estado }
        }

        fn lector(&self) -> Lector {
            Lector::new(&self.estado, &self.home)
        }

        fn raccoon(&self, name: &str, text: &str) -> PathBuf {
            let path = self.home.join(RACCOON).join(name);
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Casa {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.home);
        }
    }

    /// El ejemplo de `avance-contrato.md`, tal cual.
    const CONTRATO: &str = r#"{
  "title": "Chat: imágenes y rutas",
  "updated": "2026-11-12T15:40:00-07:00",
  "session": "00000000-0000-4000-8000-000000000001",
  "plans": [
    {
      "name": "Imágenes y texto largo",
      "plan": "docs/superpowers/plans/2026-11-12-mapache-chat-imagenes-y-texto-largo.md",
      "worktree": "~/Sites/mapache-chat-fallas",
      "branch": "feat/chat-imagenes-y-rutas",
      "tasks": [
        {"n": 1, "title": "Pegar texto largo como bloque", "state": "approved",
         "started": "2026-11-12T13:10:00-07:00", "finished": "2026-11-12T13:52:00-07:00", "sha": "c3d13a1"},
        {"n": 3, "title": "Historial con imágenes", "state": "fixing",
         "started": "2026-11-12T14:20:00-07:00", "note": "ronda 2/5: saidAtStart lee 64 KB"},
        {"n": 5, "title": "Marcador [Image #N]", "state": "blocked",
         "note": "¿quitar el marcador o dejarlo? 3 opciones en la tarjeta"}
      ]
    }
  ]
}"#;

    fn a_las(s: &str) -> SystemTime {
        parse_time(s).unwrap()
    }

    static NINGUNO: BTreeSet<String> = BTreeSet::new();

    /// Cinco minutos después del `updated` de `CONTRATO`.
    fn ese_dia() -> SystemTime {
        a_las("2026-11-12T15:45:00-07:00")
    }

    #[test]
    fn reads_the_raccoon_contract() {
        let casa = Casa::new("contrato");
        casa.raccoon("2026-11-12-chat.json", CONTRATO);
        let planes = casa.lector().vivos(ese_dia(), &NINGUNO);
        assert_eq!(
            planes,
            [Plan {
                id: "raccoon:2026-11-12-chat/Imágenes y texto largo".into(),
                updated: a_las("2026-11-12T15:40:00-07:00"),
                viejo: false,
                session: Some("00000000-0000-4000-8000-000000000001".into()),
                name: "Imágenes y texto largo".into(),
                number: None,
                worktree: Some(casa.home.join("Sites/mapache-chat-fallas")),
                branch: "feat/chat-imagenes-y-rutas".into(),
                tasks: vec![
                    Tarea {
                        n: 1,
                        title: "Pegar texto largo como bloque".into(),
                        state: Estado::Approved,
                        started: Some(a_las("2026-11-12T13:10:00-07:00")),
                        finished: Some(a_las("2026-11-12T13:52:00-07:00")),
                        note: String::new(),
                    },
                    Tarea {
                        n: 3,
                        title: "Historial con imágenes".into(),
                        state: Estado::Fixing,
                        started: Some(a_las("2026-11-12T14:20:00-07:00")),
                        finished: None,
                        note: "ronda 2/5: saidAtStart lee 64 KB".into(),
                    },
                    Tarea {
                        n: 5,
                        title: "Marcador [Image #N]".into(),
                        state: Estado::Blocked,
                        started: None,
                        finished: None,
                        note: "¿quitar el marcador o dejarlo? 3 opciones en la tarjeta".into(),
                    },
                ],
            }]
        );
    }

    #[test]
    fn both_folders_are_read() {
        let casa = Casa::new("carpetas");
        casa.raccoon("a.json", CONTRATO);
        fs::write(casa.estado.join(DIR).join("a.json"), CONTRATO).unwrap();
        // Lo que no es un avance: la página que dibuja Raccoon, uno a medio guardar y una carpeta.
        casa.raccoon("a.html", CONTRATO);
        casa.raccoon("b.json.tmp", CONTRATO);
        casa.raccoon(".c.1.tmp", CONTRATO);
        fs::create_dir(casa.home.join(RACCOON).join("d.json")).unwrap();
        let ids: Vec<_> = casa
            .lector()
            .vivos(ese_dia(), &NINGUNO)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(
            ids,
            [
                "tsuba:a/Imágenes y texto largo",
                "raccoon:a/Imágenes y texto largo"
            ]
        );
    }

    #[test]
    fn unknown_fields_and_states_are_skipped() {
        let casa = Casa::new("raros");
        casa.raccoon(
            "a.json",
            r#"{"updated":"2026-11-12T15:40:00-07:00","session":"","futuro":[1],"plans":[
                7,
                {"name":"Uno","color":"rojo","worktree":"relativa/no","branch":3,"tasks":[
                  {"n":1,"title":"a","state":"merging"},
                  "no es una tarea",
                  {"title":"sin número","state":"pending","started":"ayer"}]},
                {"name":"Sin tareas"}]}"#,
        );
        let planes = casa.lector().vivos(ese_dia(), &NINGUNO);
        let [uno, dos] = &planes[..] else {
            panic!("{planes:?}")
        };
        assert_eq!(
            (&uno.session, &uno.worktree, uno.branch.as_str()),
            (&None, &None, "")
        );
        let tareas: Vec<_> = uno
            .tasks
            .iter()
            .map(|t| (t.n, t.title.as_str(), t.state, t.started))
            .collect();
        assert_eq!(
            tareas,
            [
                (1, "a", Estado::Desconocido, None),
                (3, "sin número", Estado::Pending, None)
            ]
        );
        assert!(dos.tasks.is_empty());
    }

    #[test]
    fn the_id_is_its_name_and_not_its_place() {
        let casa = Casa::new("ids");
        let plan = |name: &str| format!(r#"{{"name":"{name}","tasks":[]}}"#);
        let ids = |names: &[&str]| -> Vec<String> {
            let planes: Vec<_> = names.iter().map(|n| plan(n)).collect();
            casa.raccoon("a.json", &format!(r#"{{"plans":[{}]}}"#, planes.join(",")));
            let planes = casa.lector().vivos(SystemTime::now(), &NINGUNO);
            planes.into_iter().map(|p| p.id).collect()
        };
        assert_eq!(ids(&["Uno"]), ["raccoon:a/Uno"]);
        assert_eq!(ids(&["Antes", "Uno"]), ["raccoon:a/Antes", "raccoon:a/Uno"]);
        assert_eq!(
            ids(&["Uno", "Uno", "Dos", "Uno"]),
            [
                "raccoon:a/Uno",
                "raccoon:a/Uno#2",
                "raccoon:a/Dos",
                "raccoon:a/Uno#3"
            ]
        );
    }

    #[test]
    fn a_folder_that_holds_the_home_is_not_a_worktree() {
        let home = Path::new("/Users/ana");
        for ancha in [
            "~",
            "~/",
            "/Users/ana",
            "/Users/ana/",
            "/Users",
            "/",
            "Sites/x",
        ] {
            assert_eq!(carpeta(ancha, home), None, "{ancha}");
        }
        for buena in ["~/Sites/x", "/Users/ana/Sites/x"] {
            assert_eq!(carpeta(buena, home), Some("/Users/ana/Sites/x".into()));
        }
    }

    #[test]
    fn a_half_written_file_keeps_the_last_good_one() {
        let casa = Casa::new("a-medias");
        let path = casa.raccoon("a.json", CONTRATO);
        let mut lector = casa.lector();
        let bueno = lector.vivos(ese_dia(), &NINGUNO);
        assert_eq!(bueno.len(), 1);
        for malo in [
            &CONTRATO[..CONTRATO.len() / 2],
            "",
            "[]",
            r#"{"title":"x"}"#,
        ] {
            fs::write(&path, malo).unwrap();
            assert_eq!(lector.vivos(ese_dia(), &NINGUNO), bueno, "{malo:?}");
        }
        // El siguiente entero lo reemplaza, y borrado se va.
        fs::write(&path, CONTRATO.replace("Imágenes y texto largo", "Otro")).unwrap();
        assert_eq!(lector.vivos(ese_dia(), &NINGUNO)[0].name, "Otro");
        fs::remove_file(&path).unwrap();
        assert_eq!(lector.vivos(ese_dia(), &NINGUNO), []);
    }

    #[test]
    fn a_change_of_the_same_size_is_read() {
        let casa = Casa::new("mismo-tamano");
        let path = casa.raccoon("a.json", &CONTRATO.replace("approved", "pending"));
        let mut lector = casa.lector();
        let estado = |lector: &mut Lector| lector.vivos(ese_dia(), &NINGUNO)[0].tasks[0].state;
        let pon = |hora: SystemTime| {
            let f = fs::File::options().write(true).open(&path).unwrap();
            f.set_modified(hora).unwrap();
        };
        pon(ese_dia());
        assert_eq!(estado(&mut lector), Estado::Pending);
        // Con la misma fecha y el mismo tamaño no se vuelve a abrir.
        fs::write(&path, CONTRATO.replace("approved", "blocked")).unwrap();
        pon(ese_dia());
        assert_eq!(estado(&mut lector), Estado::Pending);
        pon(ese_dia() + Duration::from_secs(1));
        assert_eq!(estado(&mut lector), Estado::Blocked);
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_tried_again() {
        use std::os::unix::fs::PermissionsExt;

        let casa = Casa::new("sin-permiso");
        let path = casa.raccoon("a.json", CONTRATO);
        let deja =
            |modo: u32| fs::set_permissions(&path, fs::Permissions::from_mode(modo)).unwrap();
        let mut lector = casa.lector();
        deja(0o000);
        assert_eq!(lector.vivos(ese_dia(), &NINGUNO), []);
        deja(0o600);
        assert_eq!(lector.vivos(ese_dia(), &NINGUNO).len(), 1);
    }

    #[test]
    fn a_finished_plan_stays_when_raccoon_archives_it() {
        // Raccoon mueve a `archivo/` el archivo de un plan a los segundos de terminar.
        let casa = Casa::new("archivo");
        let path = casa.raccoon("a.json", CONTRATO);
        let mut lector = casa.lector();
        let antes = lector.vivos(ese_dia(), &NINGUNO);
        assert_eq!(antes.len(), 1);
        let archivo = casa.home.join(RACCOON).join("archivo");
        fs::create_dir(&archivo).unwrap();
        fs::rename(path, archivo.join("a.json")).unwrap();
        assert_eq!(lector.vivos(ese_dia(), &NINGUNO), antes, "con el mismo id");
    }

    #[test]
    fn a_day_without_changes_hides_it() {
        let casa = Casa::new("un-dia");
        casa.raccoon("a.json", CONTRATO);
        let mut lector = casa.lector();
        assert_eq!(
            lector
                .vivos(a_las("2026-11-13T15:39:00-07:00"), &NINGUNO)
                .len(),
            1
        );
        assert_eq!(
            lector.vivos(a_las("2026-11-13T15:41:00-07:00"), &NINGUNO),
            []
        );
    }

    #[test]
    fn an_old_plan_of_a_command_has_no_plan_card() {
        let casa = Casa::new("viejo");
        // Dos días sin tocar: sin `siempre`, ni se abre.
        let hace = SystemTime::now() - 2 * VIDA;
        for path in [
            casa.estado.join(DIR).join("chat.json"),
            casa.estado.join(DIR).join("otro.json"),
            casa.home.join(RACCOON).join("chat.json"),
        ] {
            fs::write(&path, CONTRATO).unwrap();
            let archivo = fs::File::options().write(true).open(&path).unwrap();
            archivo.set_modified(hace).unwrap();
        }
        let mut lector = casa.lector();
        let siempre = BTreeSet::from(["chat".to_owned()]);
        let planes = lector.vivos(SystemTime::now(), &siempre);
        // El de Raccoon se llama igual, pero no es de un mando.
        let ids: Vec<_> = planes.iter().map(|p| (p.id.as_str(), p.viejo)).collect();
        assert_eq!(ids, [("tsuba:chat/Imágenes y texto largo", true)]);
        // La tarjeta del plan no vuelve: ni en el panel de su sesión ni en los de su carpeta.
        let mut mesa = Mesa::new();
        mesa.sesion(ORQUESTA, "00000000-0000-4000-8000-000000000001");
        assert!(mesa.tarjetas(&planes).is_empty());
        let planes = lector.vivos(ese_dia(), &siempre);
        assert!(planes.iter().all(|p| !p.viejo), "{planes:?}");
        assert_eq!(mesa.tarjetas(&planes).len(), 1, "con cambios sí sale");
        assert!(lector.vivos(SystemTime::now(), &NINGUNO).is_empty());
    }

    #[test]
    fn a_plan_knows_its_file() {
        let mut p = plan("a/b", &[]);
        assert!(!p.es_de("a"), "es de Raccoon");
        p.id = "tsuba:uno/a/b".into();
        assert!(p.es_de("uno") && !p.es_de("un") && !p.es_de("uno/a"));
    }

    #[test]
    fn without_a_believable_time_the_file_says_it() {
        // Sin `updated`, con uno que no se entiende y con uno que todavía no llega: la fecha del archivo.
        for (i, otro) in [
            r#""x":1"#,
            r#""updated":"ayer""#,
            r#""updated":"2099-01-01T00:00:00Z""#,
        ]
        .into_iter()
        .enumerate()
        {
            let casa = Casa::new(&format!("sin-hora-{i}"));
            let text = CONTRATO.replace(r#""updated": "2026-11-12T15:40:00-07:00""#, otro);
            let path = casa.raccoon("a.json", &text);
            let escrito = fs::metadata(&path).unwrap().modified().unwrap();
            let planes = casa.lector().vivos(SystemTime::now(), &NINGUNO);
            assert_eq!(planes[0].updated, escrito, "{otro}");
        }
    }

    #[test]
    fn the_number_comes_from_the_file_name() {
        for (ruta, n) in [
            (
                "docs/superpowers/plans/2026-12-11-tsuba-v1-7-github.md",
                Some("7"),
            ),
            (
                "docs/superpowers/plans/2026-12-11-tsuba-v1-6c-marco-v2.md",
                Some("6c"),
            ),
            ("2026-12-11-tsuba-v1-12-barra-panel-markdown.md", Some("12")),
            (
                "docs/superpowers/plans/2026-11-15-raccoon-2a-ventana.md",
                Some("2a"),
            ),
            (
                "docs/superpowers/plans/2026-11-16-raccoon-visores-1.md",
                Some("1"),
            ),
            ("docs/superpowers/plans/2026-11-20-rutinas.md", None),
            ("docs/plans/v2/2026-11-20-error-404.md", None),
            // Un issue no es un plan.
            ("https://github.com/estudio-ana/tablero/issues/14", None),
            ("", None),
        ] {
            assert_eq!(numero(ruta).as_deref(), n, "{ruta}");
        }
    }

    #[test]
    fn control_characters_never_reach_the_card() {
        let casa = Casa::new("control");
        let sucio = r#"a\u001b[31mb\u0007\u0000\nc"#;
        casa.raccoon(
            "a.json",
            &format!(
                r#"{{"session":"{sucio}","plans":[{{"name":"{sucio}","branch":"{sucio}","tasks":[{{"title":"{sucio}","note":"{sucio}"}}]}}]}}"#
            ),
        );
        let p = &casa.lector().vivos(SystemTime::now(), &NINGUNO)[0];
        for texto in [&p.name, &p.branch, &p.tasks[0].title, &p.tasks[0].note] {
            assert!(!texto.chars().any(char::is_control), "{texto:?}");
            assert!(texto.starts_with("a[31mb c"), "{texto:?}");
        }
    }

    #[test]
    fn limits_hold() {
        let casa = Casa::new("limites");
        let largo = "á".repeat(10_000);
        let tarea = format!(r#"{{"n":1,"title":"{largo}","state":"pending","note":"{largo}"}}"#);
        casa.raccoon(
            "a.json",
            &format!(
                r#"{{"plans":[{{"name":"uno\ndos {largo}","branch":"{largo}","tasks":[{tarea}]}}]}}"#
            ),
        );
        let muchos = vec![r#"{"name":"b","tasks":[]}"#; 40].join(",");
        casa.raccoon("b.json", &format!(r#"{{"plans":[{muchos}]}}"#));
        let corta = r#"{"n":1,"title":"a","state":"pending"}"#;
        let tareas = vec![corta; 500].join(",");
        casa.raccoon(
            "c.json",
            &format!(r#"{{"plans":[{{"name":"c","tasks":[{tareas}]}}]}}"#),
        );
        casa.raccoon(
            "d.json",
            &format!(
                r#"{{"plans":[{{"name":"d"}}],"x":"{}"}}"#,
                "a".repeat(2 << 20)
            ),
        );
        let planes = casa.lector().vivos(SystemTime::now(), &NINGUNO);
        let de = |f: &str| {
            let id = format!("raccoon:{f}/");
            planes
                .iter()
                .filter(|p| p.id.starts_with(&id))
                .collect::<Vec<_>>()
        };
        let a = de("a")[0];
        assert!(a.name.starts_with("uno dos á"), "en una línea: {}", a.name);
        for texto in [&a.name, &a.branch, &a.tasks[0].title, &a.tasks[0].note] {
            assert_eq!(texto.chars().count(), MAX_TEXTO);
        }
        assert_eq!(de("b").len(), MAX_PLANES);
        assert_eq!(de("c")[0].tasks.len(), MAX_TAREAS);
        assert!(de("d").is_empty());
    }

    // --- Qué tarjeta le toca a cada panel.

    const ORQUESTA: &str = "1-1";
    const OBRA: &str = "1-2";
    const OTRO: &str = "1-3";

    /// Un plan en `/r/obra`, dirigido por la sesión `s-1`, con sus tareas en estos estados: la `n` empieza en el
    /// minuto `n` y acaba dos después.
    fn plan(name: &str, tareas: &[Estado]) -> Plan {
        let min = |m: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(m * 60);
        Plan {
            id: format!("raccoon:a/{name}"),
            updated: min(100),
            viejo: false,
            session: Some("s-1".into()),
            name: name.into(),
            number: Some("7".into()),
            worktree: Some("/r/obra".into()),
            branch: "obra".into(),
            tasks: (1..)
                .zip(tareas)
                .map(|(n, &state)| Tarea {
                    n,
                    title: format!("tarea {n}"),
                    state,
                    started: (state != Estado::Pending).then(|| min(n.into())),
                    finished: (state == Estado::Approved).then(|| min(u64::from(n) + 2)),
                    note: String::new(),
                })
                .collect(),
        }
    }

    /// Los paneles: el orquestador en `/r/main`, con Claude en la sesión `s-1`; una shell en `/r/obra/src`, y otra en
    /// `/r/obrador`, que solo se parece.
    struct Mesa {
        panes: Panes,
        relanzar: Relaunches,
    }

    impl Mesa {
        fn new() -> Mesa {
            let mut mesa = Mesa {
                panes: Panes::default(),
                relanzar: Relaunches::default(),
            };
            for (pane, cwd) in [
                (ORQUESTA, "/r/main"),
                (OBRA, "/r/obra/src"),
                (OTRO, "/r/obrador"),
            ] {
                mesa.dice(ToPlugin::PaneOpened {
                    pane: pane.into(),
                    cwd: Some(cwd.into()),
                });
            }
            mesa.corre(ORQUESTA, Some("claude"));
            mesa.sesion(ORQUESTA, "s-1");
            mesa
        }

        fn dice(&mut self, msg: ToPlugin) {
            self.panes.apply(&msg, SystemTime::UNIX_EPOCH);
        }

        fn corre(&mut self, pane: &str, program: Option<&str>) {
            self.dice(ToPlugin::Foreground {
                pane: pane.into(),
                program: program.map(Into::into),
            });
        }

        /// Una captura de la línea de estado, como las de `Watcher::newest`: de ella solo se sabe la sesión.
        fn sesion(&mut self, pane: &str, session: &str) {
            let stdin = format!(r#"{{"session_id":"{session}"}}"#);
            let mut c = crate::lineas::parse(stdin.as_bytes()).unwrap();
            c.pane = Some(pane.into());
            self.relanzar.capture(&c);
        }

        fn estado(&mut self, pane: &str, state: RunState, kind: BlockedKind) {
            let msg = ToPlugin::ProgramStatus {
                pane: pane.into(),
                id: "s".into(),
                app: "claude-code".into(),
                state,
                kind,
                progress: None,
                title: String::new(),
                message: String::new(),
            };
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(700);
            self.panes.apply(&msg, at);
        }

        /// Sin nadie que trabaje por dentro.
        fn tarjetas(&self, planes: &[Plan]) -> BTreeMap<PaneRef, PlanCard> {
            let (sesiones, tokens, metas, nombres) = Default::default();
            let dentro = Dentro::new(&sesiones, planes, &tokens, &metas, &nombres, "es", 0);
            tarjetas(planes, &self.panes, &self.relanzar, &dentro)
        }

        /// El nombre del plan de cada panel que tiene.
        fn nombres(&self, planes: &[Plan]) -> Vec<(String, String)> {
            let t = self.tarjetas(planes);
            t.into_iter().map(|(p, c)| (p, c.name)).collect()
        }
    }

    fn de(pares: &[(&str, &str)]) -> Vec<(String, String)> {
        let par = |(a, b): &(&str, &str)| (a.to_string(), b.to_string());
        pares.iter().map(par).collect()
    }

    use Estado::{Approved, Blocked, Desconocido, Fixing, Implementing, Pending, Reviewing};

    #[test]
    fn the_card_reads_like_the_mock() {
        let mut estados = vec![Approved; 7];
        estados.extend([Implementing, Pending, Pending, Pending]);
        let t = Mesa::new().tarjetas(&[plan("GitHub, nativo", &estados)]);
        let card = &t[ORQUESTA];
        assert_eq!(
            PlanCard {
                finished: Vec::new(),
                ..card.clone()
            },
            PlanCard {
                id: "raccoon:a/GitHub, nativo".into(),
                number: Some("7".into()),
                name: "GitHub, nativo".into(),
                branch: "obra".into(),
                started: Some(60),
                updated: 6000,
                total: 11,
                current: Some(PlanTask {
                    n: 8,
                    title: "tarea 8".into(),
                    started: Some(480),
                }),
                finished: Vec::new(),
                pending: [9, 10, 11]
                    .map(|n| PlanTask {
                        n,
                        title: format!("tarea {n}"),
                        started: None,
                    })
                    .to_vec(),
                agent: Some(ORQUESTA.into()),
                working: false,
                stuck: None,
                ..Default::default()
            }
        );
        assert_eq!(card.finished.len(), 7);
        assert_eq!(
            card.finished[6],
            PlanDone {
                title: "tarea 7".into(),
                secs: Some(120),
                failed: false,
            }
        );
    }

    #[test]
    fn every_task_is_in_one_place() {
        let mesa = Mesa::new();
        let faltan = |tareas: &[Estado]| {
            let card = mesa
                .tarjetas(&[plan("a", tareas)])
                .remove(ORQUESTA)
                .unwrap();
            let van = card.finished.len() + card.pending.len() + card.current.iter().count();
            assert_eq!(van, card.total as usize, "{tareas:?}");
            card.pending.iter().map(|t| t.n).collect::<Vec<_>>()
        };
        assert_eq!(faltan(&[Pending, Pending]), [1, 2]);
        assert_eq!(faltan(&[Approved, Implementing, Pending]), [3]);
        // Corren dos: la que no se ve arriba también falta.
        assert_eq!(faltan(&[Reviewing, Implementing, Pending]), [1, 3]);
        assert_eq!(faltan(&[Fixing, Implementing, Desconocido]), [3]);
        assert!(faltan(&[Approved, Approved]).is_empty());
    }

    #[test]
    fn the_agent_is_the_one_of_the_session() {
        let mut mesa = Mesa::new();
        // En el worktree también corre un Claude, que pide permiso: no es el del plan.
        mesa.corre(OBRA, Some("claude"));
        mesa.estado(OBRA, RunState::Blocked, BlockedKind::Permission);
        mesa.estado(ORQUESTA, RunState::Working, BlockedKind::None);
        let t = mesa.tarjetas(&[plan("a", &[Implementing])]);
        assert_eq!(t.keys().collect::<Vec<_>>(), [ORQUESTA], "solo en la suya");
        let card = &t[ORQUESTA];
        assert_eq!(card.agent.as_deref(), Some(ORQUESTA));
        assert_eq!((card.working, &card.stuck), (true, &None));
        mesa.estado(ORQUESTA, RunState::Blocked, BlockedKind::Permission);
        let t = mesa.tarjetas(&[plan("a", &[Implementing])]);
        let espera = Stuck::Waiting {
            kind: BlockedKind::Permission,
            since: 700,
        };
        let card = &t[ORQUESTA];
        assert_eq!((card.working, &card.stuck), (false, &Some(espera)));
    }

    #[test]
    fn without_a_session_the_worktree_decides() {
        let mut mesa = Mesa::new();
        let mut p = plan("a", &[Implementing]);
        p.session = None;
        // Una terminal sin agente no lleva el plan.
        assert!(mesa.tarjetas(std::slice::from_ref(&p)).is_empty());
        mesa.corre(OBRA, Some("claude"));
        mesa.estado(OBRA, RunState::Working, BlockedKind::None);
        let t = mesa.tarjetas(std::slice::from_ref(&p));
        assert_eq!(
            (t[OBRA].agent.as_deref(), t[OBRA].working),
            (Some(OBRA), true)
        );
        // Una sesión que no corre en ningún panel, o que ya se fue del suyo, es como si no hubiera.
        p.session = Some("s-9".into());
        assert_eq!(
            mesa.tarjetas(std::slice::from_ref(&p))[OBRA]
                .agent
                .as_deref(),
            Some(OBRA)
        );
        p.session = Some("s-1".into());
        mesa.corre(ORQUESTA, None);
        let t = mesa.tarjetas(&[p]);
        assert_eq!(t.keys().collect::<Vec<_>>(), [OBRA]);
        assert_eq!(t[OBRA].agent.as_deref(), Some(OBRA));
    }

    #[test]
    fn the_session_wins_over_the_folder() {
        let mut mesa = Mesa::new();
        mesa.corre(OBRA, Some("claude"));
        mesa.sesion(OBRA, "s-2");
        let mut carpeta = plan("el de la carpeta", &[Implementing]);
        carpeta.session = None;
        let mut suyo = plan("el de su sesión", &[Implementing]);
        suyo.session = Some("s-2".into());
        suyo.worktree = Some("/r/lejos".into());
        // Aunque sea más viejo.
        suyo.updated = SystemTime::UNIX_EPOCH;
        assert_eq!(
            mesa.nombres(&[carpeta, suyo]),
            de(&[(OBRA, "el de su sesión")])
        );
    }

    #[test]
    fn ties_never_jump() {
        let mesa = Mesa::new();
        let gana = |planes: &[Plan]| mesa.tarjetas(planes)[ORQUESTA].name.clone();
        // Dos de un mismo archivo: el de la tarea en curso que empezó después.
        let uno = plan("uno", &[Approved, Implementing]);
        let dos = plan("dos", &[Approved, Approved, Implementing]);
        assert_eq!(gana(&[uno.clone(), dos.clone()]), "dos");
        assert_eq!(gana(&[dos.clone(), uno.clone()]), "dos");
        // Iguales en todo: el primero del archivo.
        let otro = plan("otro", &[Approved, Implementing]);
        assert_eq!(gana(&[uno.clone(), otro.clone()]), "uno");
        assert_eq!(gana(&[otro, uno.clone()]), "otro");
        // Uno que sigue va antes que uno que ya acabó.
        let listo = plan("listo", &[Approved; 5]);
        assert_eq!(gana(&[listo.clone(), uno.clone()]), "uno");
        // También entre una tarea y la siguiente, cuando no corre ninguna.
        let entre = plan("entre", &[Approved, Pending]);
        assert_eq!(gana(&[listo, entre]), "entre");
        // Pero el que cambió después gana a todos.
        let mut nuevo = plan("nuevo", &[Pending]);
        nuevo.updated += Duration::from_secs(1);
        assert_eq!(gana(&[uno, dos, nuevo]), "nuevo");
    }

    #[test]
    fn the_running_task_is_the_one_that_matters() {
        let mesa = Mesa::new();
        let mira = |tareas: &[Estado]| {
            let mut p = plan("a", tareas);
            for t in &mut p.tasks {
                t.note = format!("nota {}", t.n);
            }
            let card = mesa.tarjetas(&[p]).remove(ORQUESTA).unwrap();
            let hechas: Vec<_> = card
                .finished
                .iter()
                .map(|d| (d.title.clone(), d.failed))
                .collect();
            (card.current.map(|c| c.n), hechas, card.stuck)
        };
        let nota = |n: u32| {
            Some(Stuck::Note {
                text: format!("nota {n}"),
            })
        };
        let h = |n: u32, failed: bool| (format!("tarea {n}"), failed);
        assert_eq!(mira(&[Pending, Pending]), (None, vec![], None));
        assert_eq!(
            mira(&[Approved, Reviewing]),
            (Some(2), vec![h(1, false)], None)
        );
        // Sola, la que se arregla es la que corre; con otra corriendo, lleva su ✕ entre las hechas.
        assert_eq!(
            mira(&[Approved, Fixing]),
            (Some(2), vec![h(1, false)], None)
        );
        assert_eq!(
            mira(&[Approved, Fixing, Implementing]),
            (Some(3), vec![h(1, false), h(2, true)], None)
        );
        // Una detenida es lo que espera a la persona, aunque otra siga.
        assert_eq!(
            mira(&[Approved, Blocked, Implementing]),
            (Some(2), vec![h(1, false)], nota(2))
        );
        assert_eq!(
            mira(&[Approved, Approved]),
            (None, vec![h(1, false), h(2, false)], None)
        );
    }

    #[test]
    fn waiting_wins_over_the_note() {
        let mut mesa = Mesa::new();
        let mut p = plan("a", &[Blocked]);
        p.tasks[0].note = "¿A o B?".into();
        let stuck = |mesa: &Mesa, p: &Plan| {
            let mut t = mesa.tarjetas(std::slice::from_ref(p));
            t.remove(ORQUESTA).unwrap().stuck
        };
        let nota = Some(Stuck::Note {
            text: "¿A o B?".into(),
        });
        assert_eq!(stuck(&mesa, &p), nota);
        // El permiso que espera en Tsuba sale aunque el OSC 7501 diga que trabaja.
        mesa.estado(ORQUESTA, RunState::Working, BlockedKind::None);
        assert_eq!(stuck(&mesa, &p), nota);
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(900);
        let espera = crate::estado::Waiting { at, raccoon: false };
        mesa.panes.asking(ORQUESTA, Some(espera), at);
        let permiso = Some(Stuck::Waiting {
            kind: BlockedKind::Permission,
            since: 900,
        });
        assert_eq!(stuck(&mesa, &p), permiso);
        // Con el plan terminado, lo que espere su agente ya es de otra cosa.
        assert_eq!(stuck(&mesa, &plan("a", &[Approved])), None);
    }

    #[test]
    fn a_plan_without_tasks_has_no_card() {
        assert!(Mesa::new().tarjetas(&[plan("a", &[])]).is_empty());
    }
}
