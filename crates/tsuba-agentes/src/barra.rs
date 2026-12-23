//! Lo que una barra del escritorio enseña de los agentes: `agentes/ahora.json`, en la carpeta de estado
//! (docs/plugins.md, «Los agentes de ahora»). `agentes` es puro: junta lo que el plugin ya sabe. `Barra` lo escribe en
//! su hilo, para que el bucle del plugin no espere al disco.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use serde::Serialize;
use tsuba_plugin::{Aviso, Clase, PaneRef, PlanCard, RunState};

use crate::avance::epoca;
use crate::cuadrilla;
use crate::dentro::{Sesion, cortar};
use crate::estado::Panes;
use crate::lineas::{Relaunches, write_json};

/// La carpeta, dentro de la de estado, y el archivo sin su `.json`.
const DIR: &str = "agentes";
const NOMBRE: &str = "ahora";
/// Lo más que mide `dice`, en bytes: es un renglón.
const MAX_DICE: usize = 200;

/// En qué anda un agente, como lo separa la barra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Anda {
    /// Pide permiso o pregunta.
    Espera,
    /// Se detuvo por un error y nadie lo ha visto.
    Error,
    Trabaja,
    /// Terminó y nadie lo ha visto.
    Listo,
    Reposo,
}

#[derive(Debug, PartialEq, Serialize)]
struct Avance<'a> {
    nombre: &'a str,
    hechas: usize,
    total: u32,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Agente<'a> {
    pane: &'a str,
    /// La carpeta donde trabaja, sin su ruta.
    nombre: String,
    agente: &'static str,
    estado: Anda,
    /// Desde cuándo, en segundos desde la época.
    desde: u64,
    /// Lo que espera, lo que hace o lo último que dijo. Puede ir vacío.
    dice: String,
    /// Cuánto contexto ha usado, de 0 a 100.
    contexto: Option<u8>,
    plan: Option<Avance<'a>>,
}

#[derive(Serialize)]
struct Archivo<'a> {
    /// El `tsuba-agentes` de esta app, para su `ir`.
    comando: Option<&'a Path>,
    agentes: Vec<Agente<'a>>,
}

/// Lo que el plugin sabe de los agentes en una vuelta de su bucle.
pub struct Sabe<'a> {
    pub panes: &'a Panes,
    pub avisos: &'a [Aviso],
    pub planes: &'a BTreeMap<PaneRef, PlanCard>,
    pub sesiones: &'a BTreeMap<String, Sesion>,
    pub relanzar: &'a Relaunches,
}

/// Los paneles con agente y estado. `vistos` son los que la persona ya vio terminar: están en reposo.
fn agentes<'a>(s: &Sabe<'a>, vistos: &BTreeSet<PaneRef>) -> Vec<Agente<'a>> {
    let uno = |pane: &'a PaneRef| {
        let v = s.panes.vista(pane)?;
        let (run, _, since) = v.estado;
        let aviso = s.avisos.iter().find(|a| a.pane == *pane);
        let espera = aviso.filter(|a| a.clase != Clase::Termino);
        let estado = match run {
            _ if espera.is_some() => Anda::Espera,
            RunState::Done | RunState::Error if vistos.contains(pane) => Anda::Reposo,
            RunState::Done => Anda::Listo,
            RunState::Error => Anda::Error,
            RunState::Idle => Anda::Reposo,
            // Un permiso ya contestado sigue en `Blocked` hasta que Claude lo dice, y no tiene aviso.
            RunState::Working | RunState::Blocked => Anda::Trabaja,
        };
        let hace = || {
            let sesion = s.sesiones.get(s.relanzar.session(pane)?)?;
            Some(cuadrilla::hace(sesion.hace.as_ref()?, s.panes.lang))
        };
        let dice = match estado {
            Anda::Trabaja => hace().or_else(|| v.said.map(str::to_owned)),
            Anda::Reposo => None,
            _ => aviso.map(|a| a.nota.as_ref().unwrap_or(&a.titulo).clone()),
        };
        let dice = dice.unwrap_or_default();
        let renglon = dice.lines().find(|l| !l.trim().is_empty());
        let carpeta = s.panes.dir(pane).and_then(Path::file_name);
        Some(Agente {
            pane,
            nombre: carpeta.map_or_else(
                || v.agent.name().to_owned(),
                |c| c.to_string_lossy().into_owned(),
            ),
            agente: v.agent.name(),
            estado,
            desde: epoca(since),
            dice: cortar(renglon.unwrap_or_default().trim(), MAX_DICE),
            contexto: s.panes.ctx(pane).map(|c| (c * 100.0).round() as u8),
            plan: s.planes.get(pane).map(|p| Avance {
                nombre: &p.name,
                hechas: p.finished.iter().filter(|t| !t.failed).count(),
                total: p.total,
            }),
        })
    };
    s.panes.refs().filter_map(uno).collect()
}

/// El archivo, y quién lo escribe. Con dos Tsubas abiertas en la misma carpeta de estado, solo el plugin que escucha ahí
/// los permisos (`manda`).
#[derive(Default)]
pub struct Barra {
    comando: Option<PathBuf>,
    manda: bool,
    vistos: BTreeSet<PaneRef>,
    dicho: Vec<u8>,
    hilo: Option<(Sender<Vec<u8>>, JoinHandle<()>)>,
}

impl Barra {
    pub fn new(comando: Option<PathBuf>) -> Barra {
        Barra {
            comando,
            ..Barra::default()
        }
    }

    /// Este plugin es el que escucha en `estado`: desde ahora escribe el archivo.
    pub fn manda(&mut self, estado: &Path) {
        let dir = estado.join(DIR);
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let hilo = thread::spawn(move || {
            while let Ok(primero) = rx.recv() {
                // De varios juntos, el último.
                let bytes = rx.try_iter().last().unwrap_or(primero);
                if let Err(err) = write_json(&dir, NOMBRE, &bytes) {
                    eprintln!("agentes: no pude escribir {NOMBRE}.json: {err}");
                }
            }
        });
        self.manda = true;
        self.hilo = Some((tx, hilo));
    }

    /// La persona ve `pane`: si su agente ya terminó, deja de estar pendiente.
    pub fn visto(&mut self, pane: &PaneRef, panes: &Panes) {
        if matches!(panes.run(pane), Some(RunState::Done | RunState::Error)) {
            self.vistos.insert(pane.clone());
        }
    }

    /// Escribe lo de ahora, si cambió.
    pub fn al_dia(&mut self, sabe: &Sabe<'_>) {
        // Otro turno: cuando termine, será otra vez nuevo.
        self.vistos
            .retain(|p| matches!(sabe.panes.run(p), Some(RunState::Done | RunState::Error)));
        if self.manda {
            let agentes = agentes(sabe, &self.vistos);
            self.escribe(agentes);
        }
    }

    /// Tsuba se cierra: ya no hay agentes que enseñar. Espera a que quede escrito.
    pub fn adios(mut self) {
        if self.manda {
            self.escribe(Vec::new());
        }
        if let Some((tx, hilo)) = self.hilo.take() {
            drop(tx);
            let _ = hilo.join();
        }
    }

    fn escribe(&mut self, agentes: Vec<Agente<'_>>) {
        let archivo = Archivo {
            comando: self.comando.as_deref(),
            agentes,
        };
        let Ok(bytes) = serde_json::to_vec(&archivo) else {
            return;
        };
        if bytes != self.dicho
            && let Some((tx, _)) = &self.hilo
        {
            let _ = tx.send(bytes.clone());
            self.dicho = bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use tsuba_plugin::{BlockedKind, ToPlugin};

    use super::*;
    use crate::avisos;
    use crate::permisos::Asks;
    use crate::preguntas::Preguntas;

    const P: &str = "4127-3";

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_001_380 + secs)
    }

    fn abierto() -> Panes {
        let mut panes = Panes::default();
        let abre = ToPlugin::PaneOpened {
            pane: P.into(),
            cwd: Some("/casa/ana/kiosko".into()),
        };
        panes.apply(&abre, at(0));
        panes
    }

    fn dice(panes: &mut Panes, state: RunState, kind: BlockedKind, title: &str, secs: u64) {
        let msg = ToPlugin::ProgramStatus {
            pane: P.into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state,
            kind,
            progress: None,
            title: title.into(),
            message: String::new(),
        };
        panes.apply(&msg, at(secs));
    }

    /// El estado y el texto del único agente.
    fn uno(panes: &Panes, vistos: &BTreeSet<PaneRef>) -> (Anda, String) {
        let avisos = avisos::lista(panes, &Asks::default(), &Preguntas::default(), panes.lang);
        let sabe = Sabe {
            panes,
            avisos: &avisos,
            planes: &BTreeMap::new(),
            sesiones: &BTreeMap::new(),
            relanzar: &Relaunches::default(),
        };
        let agentes = agentes(&sabe, vistos);
        let [a] = &agentes[..] else {
            panic!("{agentes:?}");
        };
        assert_eq!(
            (a.pane, a.nombre.as_str(), a.agente),
            (P, "kiosko", "claude")
        );
        (a.estado, a.dice.clone())
    }

    #[test]
    fn each_state_says_who_needs_you() {
        let nadie = BTreeSet::new();
        let mut panes = abierto();
        dice(&mut panes, RunState::Working, BlockedKind::None, "", 1);
        assert_eq!(uno(&panes, &nadie), (Anda::Trabaja, String::new()));
        dice(
            &mut panes,
            RunState::Blocked,
            BlockedKind::Permission,
            "Borrar la carpeta",
            2,
        );
        assert_eq!(
            uno(&panes, &nadie),
            (Anda::Espera, "Borrar la carpeta".into())
        );
        dice(&mut panes, RunState::Error, BlockedKind::None, "", 3);
        assert_eq!(uno(&panes, &nadie).0, Anda::Error);
        dice(&mut panes, RunState::Idle, BlockedKind::None, "", 4);
        assert_eq!(uno(&panes, &nadie), (Anda::Reposo, String::new()));
    }

    #[test]
    fn a_pane_without_an_agent_is_not_there() {
        let panes = abierto();
        let sabe = Sabe {
            panes: &panes,
            avisos: &[],
            planes: &BTreeMap::new(),
            sesiones: &BTreeMap::new(),
            relanzar: &Relaunches::default(),
        };
        assert_eq!(agentes(&sabe, &BTreeSet::new()), []);
    }

    #[test]
    fn a_finished_one_leaves_when_seen_and_comes_back_with_another_turn() {
        let mut barra = Barra::default();
        let mut panes = abierto();
        let al_dia = |barra: &mut Barra, panes: &Panes| {
            barra.al_dia(&Sabe {
                panes,
                avisos: &[],
                planes: &BTreeMap::new(),
                sesiones: &BTreeMap::new(),
                relanzar: &Relaunches::default(),
            });
        };
        // Verlo mientras trabaja no cuenta.
        dice(&mut panes, RunState::Working, BlockedKind::None, "", 1);
        barra.visto(&P.to_owned(), &panes);
        dice(&mut panes, RunState::Done, BlockedKind::None, "Corte", 2);
        al_dia(&mut barra, &panes);
        assert_eq!(uno(&panes, &barra.vistos), (Anda::Listo, "Corte".into()));
        barra.visto(&P.to_owned(), &panes);
        al_dia(&mut barra, &panes);
        assert_eq!(uno(&panes, &barra.vistos).0, Anda::Reposo);
        dice(&mut panes, RunState::Working, BlockedKind::None, "", 3);
        al_dia(&mut barra, &panes);
        dice(&mut panes, RunState::Done, BlockedKind::None, "", 4);
        assert_eq!(uno(&panes, &barra.vistos).0, Anda::Listo);
    }

    #[test]
    fn only_the_one_in_charge_writes_and_it_empties_the_file_on_leaving() {
        let estado = std::env::temp_dir().join(format!("tsuba-barra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&estado);
        let archivo = estado.join("agentes/ahora.json");
        let mut panes = abierto();
        dice(&mut panes, RunState::Working, BlockedKind::None, "", 1);
        let (planes, sesiones, relanzar) =
            (BTreeMap::new(), BTreeMap::new(), Relaunches::default());
        let sabe = Sabe {
            panes: &panes,
            avisos: &[],
            planes: &planes,
            sesiones: &sesiones,
            relanzar: &relanzar,
        };
        let mut otra = Barra::default();
        otra.al_dia(&sabe);
        otra.adios();
        assert!(!archivo.exists());

        let mut barra = Barra::new(Some("/app/tsuba-agentes".into()));
        barra.manda(&estado);
        barra.al_dia(&sabe);
        let lee = || std::fs::read_to_string(&archivo).unwrap_or_default();
        let limite = std::time::Instant::now() + Duration::from_secs(5);
        while lee().is_empty() && std::time::Instant::now() < limite {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            lee(),
            r#"{"comando":"/app/tsuba-agentes","agentes":[{"pane":"4127-3","nombre":"kiosko","agente":"claude","estado":"trabaja","desde":1797001381,"dice":"","contexto":null,"plan":null}]}"#
        );
        barra.adios();
        assert_eq!(lee(), r#"{"comando":"/app/tsuba-agentes","agentes":[]}"#);
        let _ = std::fs::remove_dir_all(&estado);
    }
}
