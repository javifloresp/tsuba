//! «Uso» en el panel de un proyecto (spec 4.3): el costo de los agentes, sus tokens, las horas con un agente
//! trabajando y tus commits, de hoy y de los últimos 7 días.
//!
//! **Las sesiones** (P7) son las del índice del consumo (consumo.rs) cuya carpeta es la raíz del proyecto o alguno de
//! sus worktrees vivos (`ProjectOpened.dirs`), o está dentro, por componentes: `/r/tsuba` no contiene `/r/tsuba-app`.
//! Los rangos son los del consumo: Hoy y Semana, días de calendario por la hora en que empezó la sesión. Las horas con
//! un agente son la suma de lo que duró cada sesión (su tiempo activo, consumo.rs); dos agentes a la vez cuentan dos
//! veces.
//!
//! **Los commits** (P6) son los tuyos (`--author` con el `user.email` del repo; sin él, todos), de todas las ramas
//! (`--all`, sin `refs/stash`: Ruling R10) y sin merges, por la hora del commit. Los cuenta `git`, sin el repo que exporte el entorno del plugin, a lo
//! más una vez por minuto por raíz (`Commits`). Todo esto corre en el hilo del consumo (main.rs), nunca en el bucle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tsuba_plugin::{FromPlugin, Row, Slot, Summary, Tone};

use crate::consumo::{Range, Session, money, tokens_text};
use crate::idioma::t;

/// El id de la sección: otra con el mismo reemplaza a la anterior en la app.
pub const ID: &str = "hoy";
/// Cuánto vale una cuenta de commits de una raíz.
const CACHE: Duration = Duration::from_secs(60);
const NONE: &str = "—";

/// Lo de un proyecto: `[hoy, semana]`. Un costo `None` es que ninguna sesión del rango lo dijo (Codex no lo da); unos
/// commits `None`, que `git` no pudo contarlos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hoy {
    pub cost: [Option<f64>; 2],
    pub tokens: [u64; 2],
    pub busy: [Duration; 2],
    pub commits: [Option<u32>; 2],
}

/// Lo que gastaron los agentes, para el vistazo del gasto: de todas las sesiones (hoy y la semana) y de las del
/// proyecto de la pestaña (hoy). `None`: ninguna sesión lo dijo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gasto {
    pub hoy: Option<f64>,
    pub semana: Option<f64>,
    pub proyecto_hoy: Option<f64>,
}

/// Lo de las sesiones de `sessions` que corrieron en alguna de `dirs`, visto en `now`. Sin commits.
pub fn sumar(sessions: &[&Session], dirs: &[PathBuf], now: SystemTime) -> Hoy {
    sumar_si(sessions, now, |s| {
        dirs.iter()
            .any(|d| !d.as_os_str().is_empty() && s.cwd.starts_with(d))
    })
}

/// De todas las sesiones (hoy, semana) y de las que corrieron en `dirs` (hoy). `None` si ninguna lo dijo.
pub fn gasto(sessions: &[&Session], dirs: &[PathBuf], now: SystemTime) -> Gasto {
    let [hoy, semana] = sumar_si(sessions, now, |_| true).cost;
    Gasto {
        hoy,
        semana,
        proyecto_hoy: sumar(sessions, dirs, now).cost[0],
    }
}

/// Lo de las sesiones de `sessions` que cumplen `mine`, visto en `now`. Sin commits.
fn sumar_si(sessions: &[&Session], now: SystemTime, mine: impl Fn(&Session) -> bool) -> Hoy {
    let starts = [Range::Today.start(now), Range::Week.start(now)];
    let mut hoy = Hoy::default();
    for s in sessions.iter().filter(|s| mine(s)) {
        for (i, from) in starts.iter().enumerate() {
            if s.started < *from {
                continue;
            }
            if let Some(usd) = s.cost_usd {
                hoy.cost[i] = Some(hoy.cost[i].unwrap_or(0.0) + usd);
            }
            hoy.tokens[i] = hoy.tokens[i].saturating_add(s.tokens);
            hoy.busy[i] = hoy.busy[i].saturating_add(s.duration);
        }
    }
    hoy
}

/// Tus commits en el repo de `root`, `[hoy, semana]` vistos en `now`. `None` si `git` falla (no es un repo, no está
/// instalado).
pub fn commits(root: &Path, now: SystemTime) -> Option<[u32; 2]> {
    let secs = |at: SystemTime| at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (today, week) = (secs(Range::Today.start(now)), secs(Range::Week.start(now)));
    let email = git(root, &["config", "user.email"])
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty());
    let since = format!("--since=@{week}");
    // `--author` busca en «Nombre <correo>»: con los `<>` y sin expresiones regulares, `yo@x` no es `mayo@x` ni
    // `yo@x.mx`.
    let author = email.map(|e| format!("--author=<{e}>"));
    // `--exclude` va antes de `--all`: el commit de un stash es un merge, pero sus padres «index on…» y «untracked
    // files on…» no, y son tuyos y de hoy.
    let mut args = vec![
        "log",
        "--exclude=refs/stash",
        "--all",
        "--no-merges",
        since.as_str(),
    ];
    if let Some(author) = &author {
        args.extend(["--fixed-strings", author.as_str()]);
    }
    args.push("--format=%ct");
    let log = git(root, &args)?;
    let mut n = [0u32; 2];
    for at in log.lines().filter_map(|l| l.trim().parse::<u64>().ok()) {
        if at >= week {
            n[1] = n[1].saturating_add(1);
        }
        if at >= today {
            n[0] = n[0].saturating_add(1);
        }
    }
    Some(n)
}

/// `git -C <root> <args>`, su salida si terminó bien. Sin `GIT_DIR`, `GIT_WORK_TREE` ni `GIT_INDEX_FILE`: si el
/// entorno del plugin trae los de otro repo, `-C` no basta.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Los commits de cada raíz, contados hace menos de `CACHE`: la app manda `project_opened` cada vez que se asoma el
/// panel.
#[derive(Default)]
pub struct Commits {
    seen: HashMap<PathBuf, (Instant, Option<[u32; 2]>)>,
}

impl Commits {
    pub fn get(&mut self, root: &Path, now: SystemTime) -> Option<[u32; 2]> {
        self.seen.retain(|_, (at, _)| at.elapsed() < CACHE);
        if let Some((_, n)) = self.seen.get(root) {
            return *n;
        }
        let n = commits(root, now);
        self.seen.insert(root.to_path_buf(), (Instant::now(), n));
        n
    }
}

/// La sección del proyecto de `root`, en `lang`: una tabla de hoy y la semana (costo, tokens, tiempo con agentes y
/// commits) o, si ningún agente trabajó en la semana, una línea que lo dice. En el resumen, lo de hoy.
pub fn seccion(root: &Path, hoy: &Hoy, lang: &str) -> FromPlugin {
    let cost = hoy.cost.map(|c| c.map_or_else(|| NONE.into(), money));
    let tokens = hoy.tokens.map(tokens_text);
    let commits = hoy
        .commits
        .map(|c| c.map_or_else(|| NONE.into(), |n| n.to_string()));
    let summary = Summary {
        text: t(lang, "hoy").into(),
        note: format!("{} · {} tokens", cost[0], tokens[0]),
        tone: Tone::Dim,
    };
    let fila = |textos: [String; 3], hoy: Tone| {
        let cells = textos.into_iter().zip([Tone::Dim, hoy, Tone::Dim]);
        Row::Cells {
            cells: cells.collect(),
        }
    };
    let dato = |clave: &'static str, [hoy, semana]: [String; 2]| {
        fila([t(lang, clave).into(), hoy, semana], Tone::Ink)
    };
    let trabajo = hoy.cost[1].is_some() || hoy.tokens[1] > 0 || !hoy.busy[1].is_zero();
    let rows = if trabajo {
        let titulos = ["uso", "hoy", "semana-titulo"].map(|clave| t(lang, clave).to_owned());
        vec![
            fila(titulos, Tone::Dim),
            dato("costo", cost),
            dato("tokens", tokens),
            dato("tiempo-con-agentes", hoy.busy.map(horas)),
            dato("commits", commits),
        ]
    } else {
        vec![Row::Note {
            text: t(lang, "sin-agentes").into(),
            tone: Tone::Dim,
        }]
    };
    FromPlugin::ProjectSection {
        root: root.to_path_buf(),
        id: ID.into(),
        slot: Slot::Bottom,
        title: t(lang, "uso").into(),
        summary: Some(summary),
        rows,
        action: None,
    }
}

/// «2 h 10», «14 h», «35 min», «0 min». Los segundos no cuentan.
pub fn horas(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estado::Agent;
    use crate::transcripcion::tests::scratch;

    const MIN: Duration = Duration::from_secs(60);
    const DAY: Duration = Duration::from_secs(86_400);

    fn session(
        cwd: &str,
        started: SystemTime,
        tokens: u64,
        cost: Option<f64>,
        busy: Duration,
    ) -> Session {
        Session {
            agent: if cost.is_some() {
                Agent::Claude
            } else {
                Agent::Codex
            },
            project: String::new(),
            branch: None,
            title: String::new(),
            model: String::new(),
            started,
            duration: busy,
            tokens,
            cost_usd: cost,
            added: 0,
            removed: 0,
            cwd: PathBuf::from(cwd),
            side: None,
        }
    }

    fn dirs(all: &[&str]) -> Vec<PathBuf> {
        all.iter().map(PathBuf::from).collect()
    }

    /// Los renglones de la sección en `lang`: las celdas de cada fila de la tabla.
    fn tabla(hoy: &Hoy, lang: &str) -> Vec<Vec<(String, Tone)>> {
        let section = seccion(Path::new("/r/tsuba"), hoy, lang);
        let FromPlugin::ProjectSection { rows, .. } = &section else {
            panic!("{section:?}");
        };
        rows.iter()
            .map(|r| match r {
                Row::Cells { cells } => cells.clone(),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// Una fila con su etiqueta, lo de hoy y lo de la semana.
    fn fila(etiqueta: &str, hoy: &str, semana: &str) -> Vec<(String, Tone)> {
        vec![
            (etiqueta.into(), Tone::Dim),
            (hoy.into(), Tone::Ink),
            (semana.into(), Tone::Dim),
        ]
    }

    #[test]
    fn sessions_are_summed_by_project_dirs() {
        let now = SystemTime::now();
        let all = [
            session("/r/tsuba", now, 1_000, Some(1.0), 30 * MIN),
            // En un worktree, y dentro de una subcarpeta suya.
            session(
                "/r/tsuba-feat/src",
                now - 3 * DAY,
                2_000,
                Some(2.5),
                100 * MIN,
            ),
            // Otro proyecto.
            session("/r/otro", now, 4_000, Some(4.0), 60 * MIN),
            // Fuera de la semana.
            session("/r/tsuba", now - 10 * DAY, 8_000, Some(8.0), 60 * MIN),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let hoy = sumar(&refs, &dirs(&["/r/tsuba", "/r/tsuba-feat"]), now);
        assert_eq!(hoy.tokens, [1_000, 3_000]);
        assert_eq!(hoy.cost, [Some(1.0), Some(3.5)]);
        assert_eq!(hoy.busy, [30 * MIN, 130 * MIN]);
        // Los commits no los cuenta `sumar`.
        assert_eq!(hoy.commits, [None, None]);
    }

    #[test]
    fn a_prefix_is_not_a_parent() {
        let now = SystemTime::now();
        let all = [
            session("/r/tsuba-app", now, 1_000, Some(1.0), MIN),
            session("/r/tsuba/crates", now, 10, Some(0.5), MIN),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let hoy = sumar(&refs, &dirs(&["/r/tsuba"]), now);
        assert_eq!(hoy.tokens, [10, 10]);
        assert_eq!(hoy.cost, [Some(0.5), Some(0.5)]);
        // Una carpeta vacía no es la raíz de todo.
        let hoy = sumar(&refs, &dirs(&[""]), now);
        assert_eq!(hoy.tokens, [0, 0]);
    }

    #[test]
    fn no_cost_reads_as_a_dash() {
        let now = SystemTime::now();
        let codex = [session("/r/tsuba", now, 600_000, None, MIN)];
        let refs: Vec<&Session> = codex.iter().collect();
        let hoy = sumar(&refs, &dirs(&["/r/tsuba"]), now);
        assert_eq!(hoy.cost, [None, None]);
        let t = tabla(&hoy, "es");
        assert_eq!(t[1], fila("Costo", "—", "—"));
        // Sin git, los commits tampoco se saben.
        assert_eq!(t[4], fila("Commits", "—", "—"));
        assert!(!format!("{t:?}").contains("$0.00"), "{t:?}");
        let section = seccion(Path::new("/r/tsuba"), &hoy, "es");
        let FromPlugin::ProjectSection {
            summary: Some(Summary { note, .. }),
            ..
        } = &section
        else {
            panic!("{section:?}");
        };
        assert_eq!(note, "— · 600.0 k tokens");
    }

    #[test]
    fn spend_adds_today_week_and_project() {
        use crate::ajustes::tests::{local_at, viernes};

        let now = viernes();
        let lunes = local_at(12, 7, 10, 0);
        let all = [
            session(
                "/Users/ana/kiosko-api/src",
                now - 60 * MIN,
                10,
                Some(2.0),
                MIN,
            ),
            session("/Users/ana/kiosko-api", lunes, 10, Some(3.0), MIN),
            // Codex no dice su costo: no suma.
            session("/Users/ana/kiosko-api", now - 30 * MIN, 10, None, MIN),
            session("/Users/ana/estudio-ana", now - 90 * MIN, 10, Some(5.0), MIN),
            // El viernes de la semana pasada ya no cuenta.
            session("/Users/ana/estudio-ana", now - 7 * DAY, 10, Some(8.0), MIN),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let kiosko = dirs(&["/Users/ana/kiosko-api"]);
        assert_eq!(
            gasto(&refs, &kiosko, now),
            Gasto {
                hoy: Some(7.0),
                semana: Some(10.0),
                proyecto_hoy: Some(2.0),
            }
        );
        // Sin carpetas, el proyecto no se sabe; lo de todos, sí.
        assert_eq!(gasto(&refs, &[], now).proyecto_hoy, None);
        // Solo Codex: nadie dijo cuánto.
        assert_eq!(gasto(&refs[2..3], &kiosko, now), Gasto::default());
    }

    #[test]
    fn an_email_that_contains_mine_is_not_mine() {
        let repo = scratch("hoy-otro-correo");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Yo"]);
        git(&repo, &["config", "user.email", "yo@x"]);
        commit(&repo, "mío");
        // `mayo@x` contiene `yo@x`, y `yo@x.mx` empieza con él: ninguno de los dos es mío.
        for otro in ["mayo@x", "yo@x.mx"] {
            git(
                &repo,
                &[
                    "-c",
                    "user.name=Otra",
                    "-c",
                    &format!("user.email={otro}"),
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "de otra",
                ],
            );
        }
        assert_eq!(commits(&repo, SystemTime::now()), Some([1, 1]));
    }

    #[test]
    fn hours_read_naturally() {
        assert_eq!(horas(130 * MIN), "2 h 10");
        assert_eq!(horas(125 * MIN), "2 h 05");
        assert_eq!(horas(14 * 60 * MIN), "14 h");
        assert_eq!(horas(35 * MIN + Duration::from_secs(59)), "35 min");
        assert_eq!(horas(Duration::ZERO), "0 min");
    }

    /// `git` para las pruebas: sin el repo que exporte el shell, sin firmar ni hooks de tu configuración global.
    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn commit(dir: &Path, msg: &str) {
        git(dir, &["commit", "-q", "--allow-empty", "-m", msg]);
    }

    #[test]
    fn commits_are_mine_in_every_branch() {
        let repo = scratch("hoy-commits");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Yo"]);
        git(&repo, &["config", "user.email", "yo@ejemplo.com"]);
        std::fs::write(repo.join("a.txt"), "uno").unwrap();
        git(&repo, &["add", "a.txt"]);
        commit(&repo, "uno");
        commit(&repo, "dos");
        // Una rama sin fusionar: solo `--all` la ve.
        git(&repo, &["checkout", "-q", "-b", "otra"]);
        commit(&repo, "tres");
        // Una rama de otra persona, fusionada con un merge mío.
        git(&repo, &["checkout", "-q", "-b", "tema", "main"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Otra",
                "-c",
                "user.email=otra@ejemplo.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "de otra",
            ],
        );
        git(&repo, &["checkout", "-q", "main"]);
        git(&repo, &["merge", "-q", "--no-ff", "-m", "merge", "tema"]);
        // Dos stash (uno con lo no rastreado): sus «index on…» y «untracked files on…» son commits míos sin merge, pero
        // no son commits.
        std::fs::write(repo.join("a.txt"), "dos").unwrap();
        git(&repo, &["stash", "-q"]);
        std::fs::write(repo.join("a.txt"), "tres").unwrap();
        std::fs::write(repo.join("b.txt"), "nuevo").unwrap();
        git(&repo, &["stash", "-q", "-u"]);

        let now = SystemTime::now();
        assert_eq!(commits(&repo, now), Some([3, 3]));
        // Mañana siguen en la semana, pero ya no son de hoy.
        assert_eq!(commits(&repo, now + DAY), Some([0, 3]));
        // La cuenta de una raíz vale un minuto: un commit nuevo no se ve hasta entonces.
        let mut cache = Commits::default();
        assert_eq!(cache.get(&repo, now), Some([3, 3]));
        commit(&repo, "cuatro");
        assert_eq!(cache.get(&repo, now), Some([3, 3]));
        assert_eq!(commits(&repo, now), Some([4, 4]));
        // Fuera de un repo, no se sabe.
        let lejos = scratch("hoy-sin-repo");
        assert_eq!(commits(&lejos, now), None);
    }

    #[test]
    fn usage_is_a_table() {
        let hoy = Hoy {
            cost: [Some(118.40), Some(1204.85)],
            tokens: [39_400_000, 78_500_000],
            busy: [1256 * MIN, 2543 * MIN],
            commits: [Some(131), Some(321)],
        };
        let section = seccion(Path::new("/r/tsuba"), &hoy, "es");
        let FromPlugin::ProjectSection {
            root,
            id,
            slot,
            title,
            summary,
            action,
            ..
        } = &section
        else {
            panic!("{section:?}");
        };
        assert_eq!(root, Path::new("/r/tsuba"));
        assert_eq!(
            (id.as_str(), *slot, title.as_str()),
            ("hoy", Slot::Bottom, "Uso")
        );
        assert_eq!(action, &None);
        assert_eq!(
            summary,
            &Some(Summary {
                text: "Hoy".into(),
                note: "$118.40 · 39.4 M tokens".into(),
                tone: Tone::Dim,
            })
        );
        // El encabezado y sus cuatro renglones: hoy en tinta, la semana tenue.
        let encabezado = |textos: [&str; 3]| textos.map(|t| (t.to_owned(), Tone::Dim)).to_vec();
        assert_eq!(
            tabla(&hoy, "es"),
            [
                encabezado(["Uso", "Hoy", "Semana"]),
                fila("Costo", "$118.40", "$1,204.85"),
                fila("Tokens", "39.4 M", "78.5 M"),
                fila("Tiempo con agentes", "20 h 56", "42 h 23"),
                fila("Commits", "131", "321"),
            ]
        );
        let FromPlugin::ProjectSection {
            summary: Some(summary),
            ..
        } = seccion(Path::new("/r/tsuba"), &hoy, "en")
        else {
            panic!("sin resumen");
        };
        assert_eq!(summary.text, "Today");
        assert_eq!(
            tabla(&hoy, "en"),
            [
                encabezado(["Usage", "Today", "Week"]),
                fila("Cost", "$118.40", "$1,204.85"),
                fila("Tokens", "39.4 M", "78.5 M"),
                fila("Time with agents", "20 h 56", "42 h 23"),
                fila("Commits", "131", "321"),
            ]
        );
        // Un costo solo de la semana: el de hoy no se sabe.
        let semana = Hoy {
            cost: [None, Some(2.0)],
            ..hoy
        };
        assert_eq!(tabla(&semana, "es")[1], fila("Costo", "—", "$2.00"));
    }

    #[test]
    fn a_week_without_agents_says_so() {
        // Los commits son tuyos, no de un agente.
        let hoy = Hoy {
            commits: [Some(2), Some(19)],
            ..Hoy::default()
        };
        for (lang, title, text) in [
            ("es", "Uso", "Ningún agente ha trabajado aquí esta semana."),
            ("en", "Usage", "No agent has worked here this week."),
        ] {
            let section = seccion(Path::new("/r"), &hoy, lang);
            let FromPlugin::ProjectSection { title: t, rows, .. } = &section else {
                panic!("{section:?}");
            };
            assert_eq!(t, title);
            let nota = Row::Note {
                text: text.into(),
                tone: Tone::Dim,
            };
            assert_eq!(rows, &[nota]);
        }
        // Con una sesión de la semana, aunque Codex no diga su costo, la tabla.
        let hoy = Hoy {
            tokens: [0, 10],
            ..hoy
        };
        assert_eq!(tabla(&hoy, "es").len(), 5);
    }
}
