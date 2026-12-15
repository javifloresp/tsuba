//! El sondeo de segundo plano (G3): cada `FONDO`, lo que necesitan el pie (la CI de la rama del panel con foco y el
//! aviso más urgente), la sección de GitHub del panel del proyecto y la insignia de cada worktree. Aquí, lo que pide
//! (`Datos::pedir_fondo`), lo que manda a la app (`Datos::fondo`) y cómo lo dibuja. Lo que contesta GitHub se guarda
//! por ruta (`Guardado::fondo`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tsuba_plugin::{BlockedKind, Field, FromPlugin, Row, RunState, Slot, Summary, Tone};

use super::capa::{APROBACION, hace, hora_local};
use super::github::{
    Ci, Filtro, Guardado, Pestana, arreglo, checks, ci, de, issues, numero, prs, texto,
};
use super::{Datos, Llegada, clave, ruta_checks};
use crate::api::{Api, Cuota, Secret};
use crate::idioma::t;
use crate::repo::{self, Rama, Repo};

/// Cada cuánto el fondo vuelve a pedir una ruta.
pub const FONDO: Duration = Duration::from_secs(60);

/// Con el panel del proyecto fijado (R-36), lo de su repo va a este ritmo, el de la capa abierta, hasta `FIJO_VALE`
/// después del último `ProjectOpened` fijado: la app lo vuelve a mandar cada 30 s mientras sigue fijo, al terminar de
/// leer el panel. Los 15 s de más cubren una lectura lenta (R-38).
pub const FIJO: Duration = Duration::from_secs(5);
pub const FIJO_VALE: Duration = Duration::from_secs(45);

/// El id de la sección del panel del proyecto.
pub const SECCION: &str = "github";

/// Cómo empieza el botón de un renglón de la sección: `ver:<repo>:<filtro>:<número>`, como `ver:o/r:f:prs:2151`
/// (`Datos::ver`). Y el de «Ver todos», que no es de ningún repo.
pub const VER: &str = "ver:";
const VER_TODOS: &str = "ver:todos";

/// Lo más que mide el texto de un renglón, en caracteres, y cuántos renglones lleva la sección.
const MAX_RENGLON: usize = 120;
const RENGLONES: usize = 3;

/// Cómo empieza «Reintentar» en la línea del título de la sección: `seccion:reintentar:<repo>`. El de la capa,
/// `REINTENTAR`, es de lo que ella pide.
pub(super) const REINTENTAR_SECCION: &str = "seccion:reintentar:";

/// Lo último que contestó GitHub (un 200) a una ruta del fondo, con su `ETag` y el `total_count` si lo trae.
pub struct Respuesta {
    pub etag: Option<String>,
    pub body: Value,
    pub total: Option<u32>,
}

/// Por qué el último pedido de una ruta del fondo no trajo nada.
#[derive(Clone, Debug, PartialEq)]
pub enum Fallo {
    SinRed,
    /// GitHub contestó con un error que no es suyo de la persona (un 5xx).
    NoContesto,
    /// GitHub la rechazó con un 4xx (un token que no ve el repo, SAML), con lo que se dice: no se vuelve a pedir hasta
    /// «Reintentar» en la capa o hasta que cambie la cuenta.
    Rechazo(String),
    /// No hay cuota hasta esa hora: no se pide.
    Limite(SystemTime),
}

/// Lo que el fondo sabe de un repo.
#[derive(Default)]
pub struct Fondo {
    pub leidas: HashMap<String, Respuesta>,
    /// Las rutas cuyo último pedido falló. No son los `fallos` de la capa: estos solo cambian lo que dice la sección, y
    /// el de unos checks solo dice que ya no se esperan.
    pub fallos: HashMap<String, Fallo>,
    /// Cuándo se pidió cada ruta por última vez, por el fondo o por la capa: no se repite antes de `FONDO`.
    pub pedidas: HashMap<String, Instant>,
    /// Cuándo se vio por primera vez cada aviso («rev:318», «falla:<sha>»): es la hora del evento del pie.
    pub vistos: HashMap<String, SystemTime>,
    /// Cuándo contestó GitHub por última vez (un 200 o un 304), en hora del reloj: el monótono se para si la Mac duerme.
    pub leido_en: Option<SystemTime>,
}

impl Fondo {
    /// GitHub contestó a `ruta` con un 200 o un 304.
    pub(super) fn contesto(&mut self, ruta: &str) {
        self.fallos.remove(ruta);
        self.leido_en = Some(SystemTime::now());
    }

    /// Lo que contestó la capa a una de sus rutas: si es un 200, también le sirve al fondo; si es un 304 del mismo `ETag`
    /// que el fondo guarda, lo suyo sigue al día. En los dos casos, el fondo no la vuelve a pedir antes de `FONDO`.
    pub fn de_la_capa(
        &mut self,
        ruta: &str,
        fresco: Option<Respuesta>,
        etag_capa: Option<&String>,
    ) {
        match fresco {
            Some(r) => {
                self.leidas.insert(ruta.into(), r);
            }
            None => {
                let igual = self
                    .leidas
                    .get(ruta)
                    .is_some_and(|r| r.etag.as_ref() == etag_capa && etag_capa.is_some());
                if !igual {
                    return;
                }
            }
        }
        self.contesto(ruta);
        self.pedidas.insert(ruta.into(), Instant::now());
    }
}

/// Las listas que pide el fondo para `repo`: los PR que esperan tu revisión y los abiertos (el pie y las insignias) y,
/// con `proyecto`, los issues que tienes asignados (la sección del panel). Son las mismas rutas que las de los filtros
/// de la capa: lo que lee una le sirve al otro.
pub fn rutas(repo: &Repo, login: &str, proyecto: bool) -> Vec<String> {
    let mut rutas = vec![
        Filtro::Revision.ruta(repo, login),
        Filtro::TodosPr.ruta(repo, login),
    ];
    if proyecto {
        rutas.push(Filtro::Asignados.ruta(repo, login));
    }
    rutas
}

/// Un PR abierto, de `GET /pulls`: su rama, su cabeza y si la rama es de este repo.
struct Abierto {
    number: u32,
    head: String,
    sha: String,
    propia: bool,
}

fn abiertos(f: &Fondo, repo: &Repo, login: &str) -> Option<Vec<Abierto>> {
    let k = format!("{}/{}", repo.owner, repo.name);
    let r = f.leidas.get(&Filtro::TodosPr.ruta(repo, login))?;
    Some(
        arreglo(&r.body)
            .filter(|v| numero(v, "number") > 0)
            .map(|v| Abierto {
                number: numero(v, "number"),
                head: de(v, "head", "ref"),
                sha: de(v, "head", "sha"),
                propia: v
                    .get("head")
                    .and_then(|h| h.get("repo"))
                    .is_some_and(|r| texto(r, "full_name") == k),
            })
            .collect(),
    )
}

/// El PR de una rama: el de su misma rama en este repo (no el de un fork que se llama igual), o el que trajo «Revisar
/// en worktree» a `pr/<n>`.
fn pr_de<'a>(abiertos: &'a [Abierto], rama: &Rama) -> Option<&'a Abierto> {
    let nombre = rama.nombre.as_deref()?;
    abiertos
        .iter()
        .find(|p| (p.propia && p.head == nombre) || nombre == format!("pr/{}", p.number))
}

/// El commit cuya CI es la de una rama: la cabeza de su PR, si tiene (lo que GitHub tiene), o el commit en que está.
fn sha_de(abiertos: &[Abierto], rama: &Rama) -> String {
    pr_de(abiertos, rama)
        .map(|p| p.sha.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| rama.sha.clone())
}

/// Las rutas de los checks de esas ramas que el fondo tiene que pedir. Hasta que se leen los PR abiertos, ninguna: no
/// se sabe todavía si la CI de una rama es la de la cabeza de su PR.
pub fn checks_de(f: &Fondo, repo: &Repo, login: &str, ramas: &[&Rama]) -> Vec<String> {
    let k = format!("{}/{}", repo.owner, repo.name);
    let Some(abiertos) = abiertos(f, repo, login) else {
        return Vec::new();
    };
    ramas
        .iter()
        .map(|r| ruta_checks(&k, &sha_de(&abiertos, r)))
        .collect()
}

/// La CI de una rama, si GitHub dijo algo.
fn ci_de(f: &Fondo, repo: &Repo, abiertos: &[Abierto], rama: &Rama) -> Option<Ci> {
    let k = format!("{}/{}", repo.owner, repo.name);
    let r = f.leidas.get(&ruta_checks(&k, &sha_de(abiertos, rama)))?;
    Some(ci(&checks(&r.body))).filter(|c| *c != Ci::Nada)
}

/// «CI pasa», «CI falla», «CI corriendo», con su tono. Con `paso`, «CI falla · lint».
fn ci_texto(c: &Ci, paso: bool, lang: &str) -> (String, Tone) {
    match c {
        Ci::Pasa => (t(lang, "ci-pasa").into(), Tone::Green),
        Ci::Falla(nombre) if paso && !nombre.is_empty() => {
            (format!("{} · {nombre}", t(lang, "ci-falla")), Tone::Rust)
        }
        Ci::Falla(_) => (t(lang, "ci-falla").into(), Tone::Rust),
        Ci::Corriendo | Ci::Nada => (t(lang, "ci-corriendo").into(), Tone::Dim),
    }
}

/// El pie del panel con foco en `repo`: la CI de su rama (`foco`), con su ícono si ya terminó, y lo más urgente. Un PR
/// que espera tu revisión gana a la CI que falla en otra rama (`otras`, las de los worktrees del proyecto). El evento
/// lleva cuándo lo vio el plugin por primera vez, y su clic abre la capa en PR, como el atajo.
pub fn pie(
    f: &mut Fondo,
    repo: &Repo,
    login: &str,
    foco: Option<&Rama>,
    otras: &[&Rama],
    reloj: SystemTime,
    lang: &str,
) -> Vec<Field> {
    let abiertos = abiertos(f, repo, login).unwrap_or_default();
    let mut fields = Vec::new();
    if let Some(c) = foco.and_then(|r| ci_de(f, repo, &abiertos, r)) {
        let (text, tone) = ci_texto(&c, true, lang);
        let icon = match c {
            Ci::Pasa => Some("check-circle".into()),
            Ci::Falla(_) => Some("x-circle".into()),
            Ci::Corriendo | Ci::Nada => None,
        };
        fields.push(Field::Text {
            text,
            tone,
            pill: false,
            icon,
            keep: 4,
        });
    }
    let revision = f
        .leidas
        .get(&Filtro::Revision.ruta(repo, login))
        .and_then(|r| prs(&r.body).first().map(|p| p.number));
    let falla = otras.iter().find_map(|r| {
        let nombre = r.nombre.as_ref()?;
        let otra = foco.is_none_or(|foco| foco.nombre.as_ref() != Some(nombre));
        match ci_de(f, repo, &abiertos, r) {
            Some(Ci::Falla(_)) if otra => Some((nombre.clone(), sha_de(&abiertos, r))),
            _ => None,
        }
    });
    let evento = match (revision, falla) {
        (Some(n), _) => Some((
            RunState::Blocked,
            t(lang, "espera-revision").replace("{n}", &n.to_string()),
            format!("rev:{n}"),
        )),
        (None, Some((nombre, sha))) => Some((
            RunState::Error,
            t(lang, "ci-falla-en").replace("{t}", &nombre),
            format!("falla:{sha}"),
        )),
        (None, None) => None,
    };
    if let Some((state, text, clave)) = evento {
        let visto = *f.vistos.entry(clave).or_insert(reloj);
        fields.push(Field::Event {
            state: Some(state),
            text,
            time: hora_local(visto),
            button: "github-prs".into(),
            agent: String::new(),
            since: visto
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs()),
            kind: BlockedKind::None,
        });
    }
    fields
}

/// `texto`, que viene de GitHub, en una línea: los saltos y espacios se juntan en uno, sin controles ni los
/// bidireccionales, que voltean lo que se ve, y cortado a `MAX_RENGLON` con «…».
fn limpio(texto: &str) -> String {
    let bidi = |c: &char| {
        let sueltos = ['\u{61c}', '\u{200e}', '\u{200f}'];
        sueltos.contains(c) || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let visible: String = texto
        .chars()
        .filter(|c| c.is_whitespace() || !(c.is_control() || bidi(c)))
        .collect();
    let una = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    if una.chars().count() <= MAX_RENGLON {
        return una;
    }
    let mut corta: String = una.chars().take(MAX_RENGLON - 1).collect();
    corta.push('…');
    corta
}

/// Un renglón de la sección: el PR o issue `n` de la lista de `filtro` del repo `k`, por qué está ahí (`nota`) y su
/// botón, que abre la capa en él (`Datos::ver`).
fn renglon(k: &str, filtro: Filtro, n: u32, titulo: &str, nota: &str, tone: Tone) -> Row {
    let icon = match filtro.pestana() {
        Pestana::Prs => "git-pull-request",
        Pestana::Issues => "record",
    };
    Row::Item {
        icon: icon.into(),
        text: limpio(&format!("#{n} {titulo}")),
        note: nota.into(),
        tone,
        button: Some(format!("{VER}{k}:{}:{n}", filtro.boton())),
    }
}

/// Lo que pide algo de ti, a lo más `RENGLONES`: los PR con la CI que falla (solo se sabe la de los que tienen una de
/// las `ramas` de aquí), los que esperan tu revisión, y lo tuyo: tus PR y los issues que tienes asignados. Un PR sale
/// una vez, con lo más urgente. Dentro de cada razón, en el orden de GitHub.
fn pendientes(f: &Fondo, repo: &Repo, login: &str, ramas: &[&Rama], lang: &str) -> Vec<Row> {
    let cuerpo = |filtro: Filtro| {
        let leida = f.leidas.get(&filtro.ruta(repo, login));
        leida.map_or(&Value::Null, |r| &r.body)
    };
    let abiertos = abiertos(f, repo, login).unwrap_or_default();
    let fallan: Vec<u32> = ramas
        .iter()
        .filter(|r| matches!(ci_de(f, repo, &abiertos, r), Some(Ci::Falla(_))))
        .filter_map(|r| pr_de(&abiertos, r).map(|p| p.number))
        .collect();
    let todos = prs(cuerpo(Filtro::TodosPr));
    let revision = prs(cuerpo(Filtro::Revision));
    let asignados = issues(cuerpo(Filtro::Asignados));
    let falla = todos
        .iter()
        .filter(|p| fallan.contains(&p.number))
        .map(|p| (Filtro::TodosPr, p.number, &p.title, "ci-falla", Tone::Rust));
    let espera = revision.iter().map(|p| {
        (
            Filtro::Revision,
            p.number,
            &p.title,
            "espera-a-ti",
            Tone::Ink,
        )
    });
    let tuyos = todos
        .iter()
        .filter(|p| p.author == login)
        .map(|p| (Filtro::TodosPr, p.number, &p.title, "tuyo", Tone::Dim));
    let tuyas = asignados
        .iter()
        .map(|i| (Filtro::Asignados, i.number, &i.title, "tuyo", Tone::Dim));
    let k = clave(repo);
    let mut vistos = Vec::new();
    falla
        .chain(espera)
        .chain(tuyos)
        .chain(tuyas)
        .filter(|(_, n, ..)| {
            let nuevo = !vistos.contains(n);
            vistos.push(*n);
            nuevo
        })
        .take(RENGLONES)
        .map(|(filtro, n, titulo, nota, tone)| renglon(&k, filtro, n, titulo, t(lang, nota), tone))
        .collect()
}

/// Si falta la CI de alguna de las `ramas` que tienen PR: ya se pidió y todavía no contesta. Una que falló no se
/// espera: puede no llegar nunca.
fn falta_ci(f: &Fondo, repo: &Repo, abiertos: &[Abierto], ramas: &[&Rama]) -> bool {
    ramas.iter().any(|r| {
        let Some(p) = pr_de(abiertos, r) else {
            return false;
        };
        let ruta = ruta_checks(&clave(repo), &p.sha);
        f.pedidas.contains_key(&ruta) && !f.leidas.contains_key(&ruta) && fallo(f, &ruta).is_none()
    })
}

/// Por qué falló el último pedido de `ruta`. Un límite cuya hora ya pasó no cuenta.
fn fallo<'a>(f: &'a Fondo, ruta: &str) -> Option<&'a Fallo> {
    let ahora = SystemTime::now();
    f.fallos
        .get(ruta)
        .filter(|que| !matches!(que, Fallo::Limite(hasta) if *hasta <= ahora))
}

/// «No hay conexión. Lo último es de hace 12 min.», o solo lo primero si GitHub nunca contestó o lo hizo hace menos de
/// un minuto.
fn sin_conexion(f: &Fondo, lang: &str) -> String {
    let edad = f
        .leido_en
        .and_then(|t| SystemTime::now().duration_since(t).ok());
    match edad.filter(|e| e.as_secs() >= 60) {
        Some(edad) => t(lang, "sin-conexion-desde").replace("{t}", &hace(edad, lang)),
        None => t(lang, "sin-conexion").into(),
    }
}

/// La sección de GitHub del panel del proyecto de `root` (en medio, tras Worktrees): lo que pide algo de ti
/// (`pendientes`) y «Ver todos», que abre la capa. Sin nada que pida algo, lo dice, con cuántos PR hay abiertos;
/// mientras falta por llegar algo que podría pedirlo, «Leyendo GitHub…». Sin conexión, o si GitHub no contestó, la
/// acción es «Reintentar». Su renglón del resumen dice cuántos PR esperan y en cuántos worktrees falla la CI, y solo
/// esto último va en óxido.
pub fn seccion(
    f: &Fondo,
    repo: &Repo,
    root: PathBuf,
    login: &str,
    ramas: &[&Rama],
    restringida: Option<&str>,
    lang: &str,
) -> FromPlugin {
    if let Some(org) = restringida {
        return de_la_org(root, org, lang);
    }
    let leida = |filtro: Filtro| f.leidas.get(&filtro.ruta(repo, login));
    let cuantos = |filtro: Filtro| {
        leida(filtro).map(|r| {
            r.total
                .unwrap_or_else(|| u32::try_from(prs(&r.body).len()).unwrap_or(u32::MAX))
        })
    };
    let (abiertos_n, revision) = (cuantos(Filtro::TodosPr), cuantos(Filtro::Revision));
    let asignados = leida(Filtro::Asignados).is_some();
    let abiertos = abiertos(f, repo, login).unwrap_or_default();
    let fallan = ramas
        .iter()
        .filter(|r| matches!(ci_de(f, repo, &abiertos, r), Some(Ci::Falla(_))))
        .count();
    let con = |n: Option<u32>, uno: &'static str, varios: &'static str| {
        n.filter(|n| *n > 0).map(|n| {
            let clave = if n == 1 { uno } else { varios };
            t(lang, clave).replace("{n}", &n.to_string())
        })
    };
    let mut rows = pendientes(f, repo, login, ramas, lang);
    if rows.is_empty()
        && let (Some(n), Some(_), true) = (abiertos_n, revision, asignados)
        && !falta_ci(f, repo, &abiertos, ramas)
    {
        let clave = if n == 1 {
            "un-pr-abierto"
        } else {
            "n-pr-abiertos"
        };
        let hay = t(lang, clave).replace("{n}", &n.to_string());
        rows.push(Row::Note {
            text: format!("{} · {hay}", t(lang, "nada-espera")),
            tone: Tone::Dim,
        });
    }
    // Lo que salió mal en alguna lista: sin nada leído, es lo único que se dice; con algo, va debajo.
    let fallo = rutas(repo, login, true)
        .iter()
        .filter_map(|r| fallo(f, r))
        .min_by_key(|f| **f != Fallo::SinRed);
    let sin_red = fallo == Some(&Fallo::SinRed);
    let pasajero = sin_red || fallo == Some(&Fallo::NoContesto);
    let fallo = fallo.map(|f| match f {
        Fallo::SinRed => (t(lang, "sin-red").to_owned(), Tone::Dim),
        Fallo::NoContesto => (t(lang, "no-contesto").to_owned(), Tone::Rust),
        Fallo::Rechazo(que) => (que.clone(), Tone::Rust),
        Fallo::Limite(hasta) => {
            let dice = t(lang, "limite-hasta").replace("{hora}", &hora_local(*hasta));
            (dice, Tone::Amber)
        }
    });
    match &fallo {
        Some((text, tone)) => rows.push(Row::Note {
            text: if sin_red {
                sin_conexion(f, lang)
            } else {
                text.clone()
            },
            tone: tone.clone(),
        }),
        None if rows.is_empty() => rows.push(Row::Note {
            text: t(lang, "leyendo").into(),
            tone: Tone::Dim,
        }),
        None => {}
    }
    let (dice, boton) = if pasajero {
        ("reintentar", format!("{REINTENTAR_SECCION}{}", clave(repo)))
    } else {
        ("ver-todos", VER_TODOS.into())
    };
    let action = Some((t(lang, dice).into(), boton));
    if abiertos_n.is_none()
        && !asignados
        && let Some((text, tone)) = fallo
    {
        return FromPlugin::ProjectSection {
            root,
            id: SECCION.into(),
            slot: Slot::Middle,
            title: "GitHub".into(),
            summary: Some(Summary {
                text: "GitHub".into(),
                note: text,
                tone,
            }),
            rows,
            action,
        };
    }
    let fallan = u32::try_from(fallan).unwrap_or(u32::MAX);
    let partes: Vec<String> = [
        con(revision, "pr-espera", "pr-esperan"),
        con(Some(fallan), "ci-falla-en-n", "ci-falla-en-n"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let note = if partes.is_empty() {
        abiertos_n.map(|n| t(lang, "n-pr-abiertos").replace("{n}", &n.to_string()))
    } else {
        Some(partes.join(" · "))
    };
    let tone = if fallan > 0 { Tone::Rust } else { Tone::Ink };
    FromPlugin::ProjectSection {
        root,
        id: SECCION.into(),
        slot: Slot::Middle,
        title: "GitHub".into(),
        summary: note.map(|note| Summary {
            text: "GitHub".into(),
            note,
            tone,
        }),
        rows,
        action,
    }
}

/// La sección de un repo cuya org no aprobó la app: lo dice, como la capa, y ofrece «Pedir aprobación». Su clic llega
/// como el de la capa (`layer: "github"`, el id de la sección).
fn de_la_org(root: PathBuf, org: &str, lang: &str) -> FromPlugin {
    let dice = t(lang, "org-no-aprueba").replace("{org}", org);
    FromPlugin::ProjectSection {
        root,
        id: SECCION.into(),
        slot: Slot::Middle,
        title: "GitHub".into(),
        summary: Some(Summary {
            text: "GitHub".into(),
            note: dice.clone(),
            tone: Tone::Amber,
        }),
        rows: vec![
            Row::Note {
                text: dice,
                tone: Tone::Amber,
            },
            Row::Step {
                mark: "→".into(),
                tone: Tone::Amber,
                what: t(lang, "pedir-aprobacion").into(),
                file: None,
                note: String::new(),
                when: String::new(),
                button: Some(APROBACION.into()),
                marked: false,
            },
        ],
        action: None,
    }
}

/// La sección sin sesión: dice «Vincular en Ajustes» y nada más (spec 5.1).
pub fn sin_vincular(root: PathBuf, lang: &str) -> FromPlugin {
    let dice = t(lang, "vincular-en-ajustes");
    FromPlugin::ProjectSection {
        root,
        id: SECCION.into(),
        slot: Slot::Middle,
        title: "GitHub".into(),
        summary: Some(Summary {
            text: "GitHub".into(),
            note: dice.into(),
            tone: Tone::Dim,
        }),
        rows: vec![Row::Note {
            text: dice.into(),
            tone: Tone::Dim,
        }],
        action: None,
    }
}

/// La insignia de cada worktree de `root` (`(carpeta, rama)`): su PR y su CI, «PR #321 · CI pasa», en el tono de la CI.
/// Un worktree sin PR ni CI no lleva.
pub fn insignias(
    f: &Fondo,
    repo: &Repo,
    root: PathBuf,
    login: &str,
    dirs: &[(PathBuf, &Rama)],
    lang: &str,
) -> FromPlugin {
    let abiertos = abiertos(f, repo, login).unwrap_or_default();
    let badges = dirs
        .iter()
        .filter_map(|(dir, rama)| {
            let pr = pr_de(&abiertos, rama).map(|p| format!("PR #{}", p.number));
            let ci = ci_de(f, repo, &abiertos, rama).map(|c| ci_texto(&c, false, lang));
            let tone = ci.as_ref().map_or(Tone::Ink, |(_, tone)| tone.clone());
            let partes: Vec<String> = pr.into_iter().chain(ci.map(|(t, _)| t)).collect();
            (!partes.is_empty()).then(|| (dir.clone(), partes.join(" · "), tone))
        })
        .collect();
    FromPlugin::WorktreeBadges { root, badges }
}

impl Datos {
    /// Un clic en «Ver todos» (`VER_TODOS`) o en un renglón de la sección (`VER`): deja la capa en su filtro, con su PR
    /// o issue elegido, y dice en qué pestaña se abre. La capa es del repo del panel con foco: si el renglón es de
    /// otro, ese número sería de otro PR, y solo se dice la pestaña.
    pub fn ver(&mut self, button: &str) -> Option<Pestana> {
        if button == VER_TODOS {
            self.clic(Filtro::TodosPr.boton(), None);
            return Some(Pestana::Prs);
        }
        let (k, que) = button.strip_prefix(VER)?.split_once(':')?;
        let (filtro, n) = que.rsplit_once(':')?;
        let n = n.parse::<u32>().ok()?;
        let filtro = *Filtro::PRS
            .iter()
            .chain(&Filtro::ISSUES)
            .find(|f| f.boton() == filtro)?;
        if self.repo.iter().flatten().any(|r| clave(r) == k) {
            self.clic(filtro.boton(), None);
            match filtro.pestana() {
                Pestana::Prs => self.elegidos.0 = Some(n),
                Pestana::Issues => self.elegidos.1 = Some(n),
            }
        }
        Some(filtro.pestana())
    }

    /// «Reintentar» en la sección del repo `k`: lo suyo se vuelve a pedir ya, sin esperar a su ritmo. Su panel es el
    /// que está a la vista, aunque después se haya asomado otro proyecto: el fondo vuelve a él.
    pub(super) fn reintentar_seccion(&mut self, k: &str, cred: Option<(&Secret, &str)>) {
        if let Some(p) = self.proyectos.get(k) {
            self.proyecto_pedido = Some(p.0.clone());
            self.proyecto = Some(p.clone());
        }
        if let Some(g) = self.guardados.get_mut(k) {
            g.fondo.fallos.clear();
            g.fondo.pedidas.clear();
        }
        self.pedir_fondo(cred);
    }

    /// La carpeta del panel con foco, cuyo repo acaba de llegar a `poner_repo`, y su rama.
    pub fn poner_foco(&mut self, cwd: PathBuf, rama: Option<Rama>) {
        self.poner_ramas(vec![(cwd.clone(), rama)]);
        self.foco = Some(cwd);
    }

    pub(super) fn poner_ramas(&mut self, ramas: Vec<(PathBuf, Option<Rama>)>) {
        for (dir, rama) in ramas {
            match rama {
                Some(r) => _ = self.ramas.insert(dir, r),
                None => _ = self.ramas.remove(&dir),
            }
        }
    }

    /// Se abrió el panel del proyecto de `root`, con estas carpetas (la raíz y sus worktrees): su repo y sus ramas se
    /// leen en un hilo. Con `pinned`, lo de su repo va a `FIJO` por `FIJO_VALE` (R-36).
    pub fn abrir_proyecto(&mut self, root: PathBuf, dirs: Vec<PathBuf>, pinned: bool) {
        if pinned {
            self.fijado = Some((root.clone(), Instant::now() + FIJO_VALE));
        }
        self.proyecto_pedido = Some(root.clone());
        let avisar = self.avisar.clone();
        thread::spawn(move || {
            let repo = repo::del_panel(&root);
            let ramas = dirs.iter().map(|d| (d.clone(), repo::rama(d))).collect();
            avisar(Llegada::Proyecto {
                root,
                repo,
                dirs,
                ramas,
            });
        });
    }

    /// Cada cuánto se pide lo de un repo: `FIJO` si es el del proyecto (`proyecto`) y su panel sigue fijado; si no,
    /// `FONDO`.
    fn ritmo(&self, proyecto: bool) -> Duration {
        let fijo = match (&self.proyecto, &self.fijado) {
            (Some((root, ..)), Some((fijado, hasta))) => {
                proyecto && root == fijado && Instant::now() < *hasta
            }
            _ => false,
        };
        if fijo { FIJO } else { FONDO }
    }

    /// Arranca el sondeo de segundo plano (G3): un `TicFondo` cada `FIJO`, mientras viva el plugin. Cada tic pide solo
    /// lo que ya le toca (`ritmo`).
    pub fn arrancar_fondo(&mut self) {
        if self.fondo_corre {
            return;
        }
        self.fondo_corre = true;
        let avisar = self.avisar.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(FIJO);
                avisar(Llegada::TicFondo);
            }
        });
    }

    /// Los repos que mira el fondo: el del panel con foco y el del proyecto abierto, cada uno con las ramas que le tocan
    /// y si es el del proyecto (que pide también los issues).
    fn mirados(&self) -> Vec<(Repo, Vec<Rama>, bool)> {
        let mut mirados: Vec<(Repo, Vec<Rama>, bool)> = Vec::new();
        if let (Some(dir), Some(Some(repo))) = (&self.foco, &self.repo) {
            let ramas = self.ramas.get(dir).cloned().into_iter().collect();
            mirados.push((repo.clone(), ramas, false));
        }
        if let Some((_, Some(repo), dirs)) = &self.proyecto {
            let ramas = dirs.iter().filter_map(|d| self.ramas.get(d).cloned());
            match mirados.iter_mut().find(|m| clave(&m.0) == clave(repo)) {
                Some(m) => {
                    m.1.extend(ramas);
                    m.2 = true;
                }
                None => mirados.push((repo.clone(), ramas.collect(), true)),
            }
        }
        mirados
    }

    /// El sondeo de segundo plano: lo que el pie, el panel del proyecto y las insignias necesitan (`rutas` y los
    /// checks de cada rama), cada ruta a lo más una vez por `FONDO` (contando lo que ya leyó la capa), con su `ETag`, una
    /// a la vez por ruta, nada durante el límite, nada sin sesión y nada de un repo cuya org no aprobó la app.
    pub fn pedir_fondo(&mut self, cred: Option<(&Secret, &str)>) {
        let Some((token, login)) = cred else {
            return;
        };
        // Sin cuota de lo demás, nada; sin la de búsquedas, solo las búsquedas esperan.
        let sin_nada = self.sin_cuota(Cuota::Core).then_some(self.limite).flatten();
        let sin_busquedas = self
            .sin_cuota(Cuota::Search)
            .then_some(self.limite_busqueda)
            .flatten();
        let ahora = Instant::now();
        for (repo, ramas, proyecto) in self.mirados() {
            let k = clave(&repo);
            if self.restringidos.contains_key(&k) {
                continue;
            }
            let ritmo = self.ritmo(proyecto);
            let g = self.guardados.entry(k.clone()).or_default();
            let ramas: Vec<&Rama> = ramas.iter().collect();
            let mut rutas = rutas(&repo, login, proyecto);
            rutas.extend(checks_de(&g.fondo, &repo, login, &ramas));
            for ruta in rutas {
                if matches!(g.fondo.fallos.get(&ruta), Some(Fallo::Rechazo(_))) {
                    continue;
                }
                // Las búsquedas van cada `FONDO` aunque el panel esté fijado: su cuota es de unas 30 por minuto.
                let busqueda = Cuota::de_ruta(&ruta) == Cuota::Search;
                if let Some(hasta) = sin_nada.or(sin_busquedas.filter(|_| busqueda)) {
                    // No va a llegar hasta entonces: la sección lo dice y no lo espera.
                    g.fondo.fallos.insert(ruta, Fallo::Limite(hasta));
                    continue;
                }
                let cada = if busqueda { FONDO } else { ritmo };
                let reciente = g
                    .fondo
                    .pedidas
                    .get(&ruta)
                    .is_some_and(|t| ahora.duration_since(*t) < cada);
                if reciente {
                    continue;
                }
                let Some(guard) = self.encurso.tomar(&ruta) else {
                    continue;
                };
                g.fondo.pedidas.insert(ruta.clone(), ahora);
                let etag = g.fondo.leidas.get(&ruta).and_then(|r| r.etag.clone());
                let api = Api::new(self.api.clone(), Some(token.clone()));
                let (avisar, vuelta, repo) = (self.avisar.clone(), self.vuelta, k.clone());
                thread::spawn(move || {
                    let resp = api.get(&ruta, etag.as_deref());
                    avisar(Llegada::Fondo {
                        vuelta,
                        repo,
                        ruta,
                        resp,
                        guard,
                    });
                });
            }
        }
    }

    /// Las ramas de las carpetas que se miran, otra vez (`git`, en un hilo), al ritmo del fondo: pudieron cambiar sin
    /// que cambie la carpeta.
    pub(super) fn leer_ramas(&mut self) {
        let ahora = Instant::now();
        let cada = self.ritmo(true);
        if self
            .ramas_en
            .is_some_and(|t| ahora.duration_since(t) < cada)
        {
            return;
        }
        let dirs: Vec<PathBuf> = self
            .foco
            .iter()
            .chain(self.proyecto.iter().flat_map(|p| &p.2))
            .cloned()
            .collect();
        if dirs.is_empty() {
            return;
        }
        let Some(guard) = self.encurso.tomar("ramas") else {
            return;
        };
        self.ramas_en = Some(ahora);
        let avisar = self.avisar.clone();
        thread::spawn(move || {
            let ramas = dirs.into_iter().map(|d| {
                let r = repo::rama(&d);
                (d, r)
            });
            avisar(Llegada::Ramas {
                ramas: ramas.collect(),
                guard,
            });
        });
    }

    /// Lo que el fondo muestra, si cambió desde lo último que se mandó: el pie del panel con foco `pane` (en `cwd`) y la
    /// sección y las insignias del proyecto abierto. Sin sesión (`login` en `None`), el pie va vacío, la sección dice
    /// «Vincular en Ajustes» y no hay insignias.
    pub fn fondo(
        &mut self,
        pane: Option<&str>,
        cwd: Option<&Path>,
        login: Option<&str>,
        reloj: SystemTime,
    ) -> Vec<FromPlugin> {
        let mut out = Vec::new();
        if let Some(pane) = pane {
            let fields = self.pie(cwd, login, reloj);
            if self.pies.get(pane).map_or(&[][..], Vec::as_slice) != fields.as_slice() {
                self.pies.insert(pane.into(), fields.clone());
                out.push(FromPlugin::Status {
                    pane: pane.into(),
                    fields,
                });
            }
        }
        if let Some((root, Some(repo), dirs)) = &self.proyecto {
            let (seccion, insignias) = match login {
                None => (
                    sin_vincular(root.clone(), self.lang),
                    FromPlugin::WorktreeBadges {
                        root: root.clone(),
                        badges: Vec::new(),
                    },
                ),
                Some(login) => {
                    let vacio = Guardado::default();
                    let g = self.guardados.get(&clave(repo)).unwrap_or(&vacio);
                    let con_rama: Vec<(PathBuf, &Rama)> = dirs
                        .iter()
                        .filter_map(|d| self.ramas.get(d).map(|r| (d.clone(), r)))
                        .collect();
                    let ramas: Vec<&Rama> = con_rama.iter().map(|(_, r)| *r).collect();
                    (
                        seccion(
                            &g.fondo,
                            repo,
                            root.clone(),
                            login,
                            &ramas,
                            self.restringidos.get(&clave(repo)).map(String::as_str),
                            self.lang,
                        ),
                        insignias(&g.fondo, repo, root.clone(), login, &con_rama, self.lang),
                    )
                }
            };
            let nuevo = vec![seccion, insignias];
            for m in &nuevo {
                if !self.panel_enviado.contains(m) {
                    out.push(m.clone());
                }
            }
            self.panel_enviado = nuevo;
        }
        out
    }

    /// Los campos del pie de la carpeta `cwd`, si es la del foco y su repo ya se leyó.
    fn pie(&mut self, cwd: Option<&Path>, login: Option<&str>, reloj: SystemTime) -> Vec<Field> {
        let (Some(login), Some(dir)) = (login, cwd) else {
            return Vec::new();
        };
        let (Some(Some(repo)), true) = (&self.repo, self.foco.as_deref() == Some(dir)) else {
            return Vec::new();
        };
        let k = clave(repo);
        let otras: Vec<&Rama> = match &self.proyecto {
            Some((_, Some(p), dirs)) if clave(p) == k => {
                dirs.iter().filter_map(|d| self.ramas.get(d)).collect()
            }
            _ => Vec::new(),
        };
        let g = self.guardados.entry(k).or_default();
        let foco = self.ramas.get(dir);
        pie(&mut g.fondo, repo, login, foco, &otras, reloj, self.lang)
    }

    /// El panel `pane` se cerró: lo que se le mandó al pie ya no cuenta.
    pub fn soltar_panel(&mut self, pane: &str) {
        self.pies.remove(pane);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use serde_json::json;

    use super::super::Pestana;
    use super::super::tests::{aplicar_todo, datos, github_del_fondo, token};
    use super::*;
    use crate::api::tests::servidor_rutas;

    fn repo() -> Repo {
        Repo {
            root: "/w/r".into(),
            owner: "o".into(),
            name: "r".into(),
        }
    }

    fn rama(nombre: &str, sha: &str) -> Rama {
        Rama {
            nombre: Some(nombre.into()),
            sha: sha.into(),
        }
    }

    /// Lo que GitHub contestó a `ruta`.
    fn leida(f: &mut Fondo, ruta: String, body: Value) {
        let total = body
            .get("total_count")
            .and_then(Value::as_u64)
            .map(|n| n as u32);
        f.leidas.insert(
            ruta,
            Respuesta {
                etag: None,
                body,
                total,
            },
        );
    }

    /// Un PR abierto de `GET /pulls`: su rama y su cabeza, en este repo o en un fork.
    fn abierto(n: u32, head: &str, sha: &str, repo: &str) -> Value {
        json!({"number": n, "title": format!("PR {n}"), "user": {"login": "luis"},
               "head": {"ref": head, "sha": sha, "repo": {"full_name": repo}}, "base": {"ref": "main"}})
    }

    fn checks_de_ci(f: &mut Fondo, sha: &str, runs: Value) {
        leida(f, ruta_checks("o/r", sha), json!({ "check_runs": runs }));
    }

    fn run(nombre: &str, status: &str, conclusion: Option<&str>) -> Value {
        json!({"name": nombre, "status": status, "conclusion": conclusion})
    }

    /// Lo que el fondo sabe del repo del boceto: #321 (feat/vendedores) con su CI que pasa, #316 traído a `pr/316` con
    /// su CI que falla, y `main`, sin PR, con la CI que pasa.
    fn como_el_boceto() -> Fondo {
        let mut f = Fondo::default();
        leida(
            &mut f,
            Filtro::TodosPr.ruta(&repo(), "ana"),
            json!([
                abierto(321, "feat/vendedores", "c321", "o/r"),
                abierto(316, "cortes", "c316", "o/r"),
                // Un fork que propone su `main`: no es el `main` de aquí.
                abierto(300, "main", "c300", "otra/r"),
            ]),
        );
        checks_de_ci(
            &mut f,
            "c321",
            json!([run("tests", "completed", Some("success"))]),
        );
        checks_de_ci(
            &mut f,
            "c316",
            json!([
                run("tests", "completed", Some("success")),
                run("lint", "completed", Some("failure"))
            ]),
        );
        checks_de_ci(
            &mut f,
            "m1",
            json!([run("tests", "completed", Some("success"))]),
        );
        f
    }

    fn epoca(t: SystemTime) -> Option<u64> {
        Some(t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs())
    }

    #[test]
    fn the_footer_shows_the_branch_ci() {
        let mut f = como_el_boceto();
        let reloj = SystemTime::now();
        let pie = |f: &mut Fondo, r: &Rama, lang| pie(f, &repo(), "ana", Some(r), &[], reloj, lang);
        let texto = |fields: Vec<Field>| match fields.as_slice() {
            [
                Field::Text {
                    text,
                    tone,
                    pill: false,
                    icon,
                    keep: 4,
                },
            ] => (text.clone(), tone.clone(), icon.clone()),
            otro => panic!("{otro:?}"),
        };
        // La rama con PR: la CI de la cabeza del PR.
        assert_eq!(
            texto(pie(&mut f, &rama("feat/vendedores", "local"), "es")),
            ("CI pasa".into(), Tone::Green, Some("check-circle".into()))
        );
        assert_eq!(
            texto(pie(&mut f, &rama("pr/316", "local"), "es")),
            (
                "CI falla · lint".into(),
                Tone::Rust,
                Some("x-circle".into())
            )
        );
        // Sin PR, la del commit en que está.
        checks_de_ci(&mut f, "m2", json!([run("build", "in_progress", None)]));
        assert_eq!(
            texto(pie(&mut f, &rama("main", "m2"), "es")),
            ("CI corriendo".into(), Tone::Dim, None)
        );
        assert_eq!(
            texto(pie(&mut f, &rama("main", "m2"), "en")),
            ("CI running".into(), Tone::Dim, None)
        );
        // Sin checks o sin lo que contestó GitHub, nada.
        checks_de_ci(&mut f, "m3", json!([]));
        assert!(pie(&mut f, &rama("main", "m3"), "es").is_empty());
        assert!(pie(&mut f, &rama("otra", "nunca"), "es").is_empty());
    }

    #[test]
    fn the_most_urgent_event_wins() {
        let mut f = como_el_boceto();
        let antes = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_000_000);
        let main = rama("main", "m1");
        let otras = [&main, &rama("pr/316", "local")];
        let evento = |fields: &[Field]| {
            fields.iter().find_map(|f| match f {
                Field::Event {
                    state,
                    text,
                    time,
                    button,
                    agent,
                    since,
                    ..
                } => {
                    // No es de un agente, y empieza cuando se vio.
                    assert_eq!(agent, "");
                    Some((*state, text.clone(), time.clone(), *since, button.clone()))
                }
                _ => None,
            })
        };
        // Sin revisiones pendientes: la CI que falla en otra rama, con la hora en que se vio.
        let fields = pie(&mut f, &repo(), "ana", Some(&main), &otras, antes, "es");
        assert_eq!(
            evento(&fields),
            Some((
                Some(RunState::Error),
                "CI falla en pr/316".into(),
                hora_local(antes),
                epoca(antes),
                "github-prs".into()
            ))
        );
        // Llega una revisión pendiente: gana, con su propia hora; la de la CI se queda la de antes.
        leida(
            &mut f,
            Filtro::Revision.ruta(&repo(), "ana"),
            json!({"total_count": 2, "items": [
                {"number": 318, "title": "Recibos por vendedor"},
                {"number": 309, "title": "Webhooks"}
            ]}),
        );
        let ahora = antes + Duration::from_secs(3 * 3600);
        let fields = pie(&mut f, &repo(), "ana", Some(&main), &otras, ahora, "es");
        assert_eq!(
            evento(&fields),
            Some((
                Some(RunState::Blocked),
                "PR #318 espera tu revisión".into(),
                hora_local(ahora),
                epoca(ahora),
                "github-prs".into()
            ))
        );
        // La CI de la rama del foco va antes, como texto.
        assert!(matches!(&fields[0], Field::Text { text, .. } if text == "CI pasa"));
        // Más tarde, la misma revisión conserva la hora en que llegó.
        let fields = pie(
            &mut f,
            &repo(),
            "ana",
            Some(&main),
            &otras,
            ahora + Duration::from_secs(600),
            "en",
        );
        assert_eq!(
            evento(&fields).map(|e| (e.1, e.2)),
            Some(("PR #318 awaits your review".into(), hora_local(ahora)))
        );
        // La CI que falla en la rama del foco no es «otra rama»: va como texto, no como evento.
        f.leidas.remove(&Filtro::Revision.ruta(&repo(), "ana"));
        let pr316 = rama("pr/316", "local");
        let fields = pie(&mut f, &repo(), "ana", Some(&pr316), &[&pr316], antes, "es");
        assert_eq!(evento(&fields), None);
    }

    fn nota(text: &str, tone: Tone) -> Row {
        Row::Note {
            text: text.into(),
            tone,
        }
    }

    /// Un renglón de la sección; su ícono sale de su filtro.
    fn item(que: &str, text: &str, note: &str, tone: Tone) -> Row {
        let icon = if que.starts_with("f:asignados") {
            "record"
        } else {
            "git-pull-request"
        };
        Row::Item {
            icon: icon.into(),
            text: text.into(),
            note: note.into(),
            tone,
            button: Some(format!("ver:o/r:{que}")),
        }
    }

    /// Los renglones y la acción de la sección de `f`, con las ramas `ramas`.
    fn renglones(f: &Fondo, ramas: &[&Rama], lang: &str) -> (Vec<Row>, Option<(String, String)>) {
        match seccion(f, &repo(), "/w/r".into(), "ana", ramas, None, lang) {
            FromPlugin::ProjectSection { rows, action, .. } => (rows, action),
            otro => panic!("{otro:?}"),
        }
    }

    #[test]
    fn what_needs_you_goes_first() {
        let mut f = Fondo::default();
        let pr = |n: u32, de: &str, head: &str| {
            json!({"number": n, "title": format!("PR {n}"), "user": {"login": de},
                   "head": {"ref": head, "sha": format!("c{n}"), "repo": {"full_name": "o/r"}}})
        };
        let todos = Filtro::TodosPr.ruta(&repo(), "ana");
        let revision = Filtro::Revision.ruta(&repo(), "ana");
        leida(
            &mut f,
            todos.clone(),
            json!([
                pr(2160, "ana", "mio"),
                pr(2149, "luis", "reembolsos"),
                // Tuyo y con la CI que falla: sale una vez, por la CI.
                pr(2151, "ana", "portadas"),
                pr(2140, "luis", "sin-worktree"),
                pr(2130, "ana", "otro-mio"),
            ]),
        );
        leida(
            &mut f,
            revision.clone(),
            json!({"total_count": 1, "items": [{"number": 2149, "title": "PR 2149"}]}),
        );
        leida(
            &mut f,
            Filtro::Asignados.ruta(&repo(), "ana"),
            json!([
                {"number": 2148, "title": "El mostrador"},
                // `GET /issues` trae también los PR.
                {"number": 2140, "title": "PR 2140", "pull_request": {}},
            ]),
        );
        let falla = json!([run("lint", "completed", Some("failure"))]);
        checks_de_ci(&mut f, "c2151", falla.clone());
        // La CI de un PR sin rama aquí no cuenta, aunque la capa la haya leído.
        checks_de_ci(&mut f, "c2140", falla.clone());
        // Ni la de una rama de aquí sin PR.
        checks_de_ci(&mut f, "m1", falla);
        let ramas = [&rama("main", "m1"), &rama("portadas", "local")];
        let ci = |nota: &str| item("f:prs:2151", "#2151 PR 2151", nota, Tone::Rust);
        let espera = |nota: &str| item("f:revision:2149", "#2149 PR 2149", nota, Tone::Ink);
        let mio = |n: u32| {
            item(
                &format!("f:prs:{n}"),
                &format!("#{n} PR {n}"),
                "tuyo",
                Tone::Dim,
            )
        };
        assert_eq!(
            renglones(&f, &ramas, "es"),
            (
                vec![ci("CI falla"), espera("espera tu revisión"), mio(2160)],
                Some(("Ver todos".into(), "ver:todos".into()))
            )
        );
        let (rows, action) = renglones(&f, &ramas, "en");
        assert_eq!(rows[..2], [ci("CI failing"), espera("awaits your review")]);
        assert_eq!(action, Some(("See all".into(), "ver:todos".into())));
        // Sin la revisión ni la rama: los tuyos, los PR antes que los issues y en el orden de GitHub.
        leida(&mut f, revision, json!({"total_count": 0, "items": []}));
        assert_eq!(
            renglones(&f, &[], "es").0,
            [mio(2160), mio(2151), mio(2130)]
        );
        leida(&mut f, todos, json!([pr(2160, "ana", "mio")]));
        assert_eq!(
            renglones(&f, &[], "es").0,
            [
                mio(2160),
                item("f:asignados:2148", "#2148 El mostrador", "tuyo", Tone::Dim)
            ]
        );
    }

    #[test]
    fn nothing_waiting_says_so() {
        let mut f = Fondo::default();
        let todos = Filtro::TodosPr.ruta(&repo(), "ana");
        let leyendo = [nota("Leyendo GitHub…", Tone::Dim)];
        leida(
            &mut f,
            todos.clone(),
            json!([abierto(1, "a", "c1", "o/r"), abierto(2, "b", "c2", "o/r")]),
        );
        // Con una lista sin leer todavía no se sabe.
        assert_eq!(renglones(&f, &[], "es").0, leyendo);
        leida(
            &mut f,
            Filtro::Revision.ruta(&repo(), "ana"),
            json!({"total_count": 0, "items": []}),
        );
        assert_eq!(renglones(&f, &[], "es").0, leyendo);
        leida(&mut f, Filtro::Asignados.ruta(&repo(), "ana"), json!([]));
        for (lang, dice, boton) in [
            ("es", "Nada espera por ti · 2 PR abiertos", "Ver todos"),
            ("en", "Nothing is waiting for you · 2 open PRs", "See all"),
        ] {
            assert_eq!(
                renglones(&f, &[], lang),
                (
                    vec![nota(dice, Tone::Dim)],
                    Some((boton.into(), "ver:todos".into()))
                )
            );
        }
        leida(&mut f, todos, json!([abierto(1, "a", "c1", "o/r")]));
        for (lang, dice) in [
            ("es", "Nada espera por ti · 1 PR abierto"),
            ("en", "Nothing is waiting for you · 1 open PR"),
        ] {
            assert_eq!(renglones(&f, &[], lang).0, [nota(dice, Tone::Dim)]);
        }
    }

    #[test]
    fn only_what_may_pass_offers_retry() {
        let todos = Filtro::TodosPr.ruta(&repo(), "ana");
        let accion = |fallo: Fallo| {
            let mut f = Fondo::default();
            f.fallos.insert(todos.clone(), fallo);
            renglones(&f, &[], "es").1.unwrap().1
        };
        assert_eq!(accion(Fallo::SinRed), "seccion:reintentar:o/r");
        assert_eq!(accion(Fallo::NoContesto), "seccion:reintentar:o/r");
        // Reintentar no arregla un token que no ve el repo.
        let rechazo = Fallo::Rechazo("Este token no ve o/r".into());
        assert_eq!(accion(rechazo), "ver:todos");
    }

    #[test]
    fn nothing_waiting_waits_for_the_ci() {
        let mut f = Fondo::default();
        leida(
            &mut f,
            Filtro::TodosPr.ruta(&repo(), "ana"),
            json!([abierto(7, "portadas", "c7", "o/r")]),
        );
        leida(
            &mut f,
            Filtro::Revision.ruta(&repo(), "ana"),
            json!({"total_count": 0, "items": []}),
        );
        let asignados = Filtro::Asignados.ruta(&repo(), "ana");
        leida(&mut f, asignados.clone(), json!([]));
        let (main, portadas) = (rama("main", "m1"), rama("portadas", "local"));
        let leyendo = [nota("Leyendo GitHub…", Tone::Dim)];
        let nada = [nota("Nada espera por ti · 1 PR abierto", Tone::Dim)];
        // La CI de una rama sin PR no pone ningún renglón: no se espera.
        f.pedidas.insert(ruta_checks("o/r", "m1"), Instant::now());
        assert_eq!(renglones(&f, &[&main, &portadas], "es").0, nada);
        // La del PR sí, mientras no contesta.
        f.pedidas.insert(ruta_checks("o/r", "c7"), Instant::now());
        assert_eq!(renglones(&f, &[&main, &portadas], "es").0, leyendo);
        // Con un renglón que mostrar, sale ya.
        leida(
            &mut f,
            asignados.clone(),
            json!([{"number": 9, "title": "Uno"}]),
        );
        assert_eq!(
            renglones(&f, &[&main, &portadas], "es").0,
            [item("f:asignados:9", "#9 Uno", "tuyo", Tone::Dim)]
        );
        leida(&mut f, asignados, json!([]));
        checks_de_ci(
            &mut f,
            "c7",
            json!([run("tests", "completed", Some("success"))]),
        );
        assert_eq!(renglones(&f, &[&main, &portadas], "es").0, nada);
    }

    /// El proyecto `o/r`, con la rama `feat/vendedores` del PR #321 en un worktree.
    fn con_worktree(d: &mut Datos) {
        let root = con_proyecto(d);
        d.proyecto = Some((root.clone(), Some(repo()), vec![root.clone()]));
        d.ramas.insert(root, rama("feat/vendedores", "local"));
    }

    #[test]
    fn a_ci_that_never_comes_is_not_waited_for() {
        // Un commit que GitHub no tiene, un 5xx y el límite.
        for cabeza in [
            "HTTP/1.1 422 Unprocessable Entity",
            "HTTP/1.1 502 Bad Gateway",
            "HTTP/1.1 429 Too Many Requests\r\nretry-after: 600",
        ] {
            let (base, pedidos) = servidor_rutas(move |ruta| {
                if ruta.contains("/check-runs") {
                    (cabeza.into(), r#"{"message":"no"}"#.into())
                } else if ruta.starts_with("/search/") {
                    ("HTTP/1.1 200 OK".into(), r#"{"items":[]}"#.into())
                } else {
                    github_del_fondo(ruta)
                }
            });
            let t = token();
            let cred = Some((&t, "ana"));
            let (mut d, rx) = datos(&base);
            con_worktree(&mut d);
            d.pedir_fondo(cred);
            aplicar_todo(&mut d, &rx);
            d.pedir_fondo(cred);
            let mut nada = vec![nota("Nada espera por ti · 1 PR abierto", Tone::Dim)];
            // Del límite, además, se dice hasta cuándo.
            nada.extend(d.limite.map(|t| nota(&t_limite(t), Tone::Amber)));
            assert_eq!(la_seccion(&mut d).0, nada, "{cabeza}");
            pedidos_de(&pedidos);
            // Se vuelve a pedir a su ritmo, y mientras contesta no vuelve a decir que lee.
            pasa_un_minuto(&mut d);
            d.pedir_fondo(cred);
            assert_eq!(la_seccion(&mut d).0, nada, "{cabeza}");
            aplicar_todo(&mut d, &rx);
            let otra = pedidos_de(&pedidos);
            let checks = otra.iter().any(|(r, _)| r.contains("/check-runs"));
            assert_eq!(checks, !cabeza.contains("429"), "{cabeza}: {otra:?}");
        }
    }

    #[test]
    fn a_limit_is_not_reading() {
        let t = token();
        let cred = Some((&t, "ana"));
        let hasta = SystemTime::now() + Duration::from_secs(600);
        let dice = t_limite(hasta);
        // Sin cuota de nada: ninguna lista se pide, y lo dice.
        let (base, pedidos) = servidor_rutas(github_del_fondo);
        let (mut d, rx) = datos(&base);
        con_proyecto(&mut d);
        d.limite = Some(hasta);
        d.pedir_fondo(cred);
        assert_eq!(la_seccion(&mut d).0, [nota(&dice, Tone::Amber)]);
        assert!(pedidos_de(&pedidos).is_empty());
        // Sin la de búsquedas: lo demás llega, y lo que espera tu revisión no se sabe.
        let (mut d, rx2) = datos(&base);
        con_proyecto(&mut d);
        d.limite_busqueda = Some(hasta);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx2);
        assert_eq!(la_seccion(&mut d).0, [nota(&dice, Tone::Amber)]);
        // Al volver la cuota se pide, y el aviso se va.
        d.limite_busqueda = Some(SystemTime::now() - Duration::from_secs(1));
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx2);
        assert!(
            matches!(&la_seccion(&mut d).0[..], [Row::Item { text, .. }] if text == "#318 Recibos por vendedor")
        );
        drop(rx);
    }

    #[test]
    fn an_expired_limit_is_not_said() {
        let ruta = |filtro: Filtro| filtro.ruta(&repo(), "ana");
        let limite = |f: &mut Fondo, ruta: String, hasta: SystemTime| {
            f.fallos.insert(ruta, Fallo::Limite(hasta));
        };
        let ya = SystemTime::now() - Duration::from_secs(1);
        let luego = SystemTime::now() + Duration::from_secs(600);
        let leyendo = [nota("Leyendo GitHub…", Tone::Dim)];
        let mut f = Fondo::default();
        // Nunca leído: mientras dura, el límite; vencido, otra vez se lee.
        limite(&mut f, ruta(Filtro::TodosPr), luego);
        assert_eq!(
            renglones(&f, &[], "es").0,
            [nota(&t_limite(luego), Tone::Amber)]
        );
        limite(&mut f, ruta(Filtro::TodosPr), ya);
        assert_eq!(renglones(&f, &[], "es").0, leyendo);
        // Leído: sin aviso. Uno vencido tampoco tapa el de otra lista.
        leida(
            &mut f,
            ruta(Filtro::TodosPr),
            json!([abierto(7, "portadas", "c7", "o/r")]),
        );
        leida(
            &mut f,
            ruta(Filtro::Revision),
            json!({"total_count": 0, "items": []}),
        );
        leida(&mut f, ruta(Filtro::Asignados), json!([]));
        let nada = nota("Nada espera por ti · 1 PR abierto", Tone::Dim);
        assert_eq!(renglones(&f, &[], "es").0, std::slice::from_ref(&nada));
        limite(&mut f, ruta(Filtro::Asignados), luego);
        assert_eq!(
            renglones(&f, &[], "es").0,
            [nada, nota(&t_limite(luego), Tone::Amber)]
        );
        limite(&mut f, ruta(Filtro::Asignados), ya);
        // La CI de un PR que nunca llegó se vuelve a esperar.
        let (portadas, checks) = (rama("portadas", "local"), ruta_checks("o/r", "c7"));
        f.pedidas.insert(checks.clone(), Instant::now());
        limite(&mut f, checks, ya);
        assert_eq!(renglones(&f, &[&portadas], "es").0, leyendo);
    }

    #[test]
    fn a_title_from_github_is_not_trusted() {
        let mut f = Fondo::default();
        let titulo = |t: &str| json!({"items": [{"number": 7, "title": t}]});
        let revision = Filtro::Revision.ruta(&repo(), "ana");
        let visto = |f: &Fondo| match &renglones(f, &[], "es").0[0] {
            Row::Item { text, .. } => text.clone(),
            otro => panic!("{otro:?}"),
        };
        // En una línea, sin controles ni bidireccionales.
        leida(
            &mut f,
            revision.clone(),
            titulo("uno\r\n\tdos\u{2028}tres\u{1b}[31m\u{202e}x\u{2066}"),
        );
        assert_eq!(visto(&f), "#7 uno dos tres[31mx");
        // Cortado, en un límite de carácter.
        leida(&mut f, revision.clone(), titulo(&"ñ".repeat(5000)));
        let largo = visto(&f);
        assert_eq!(largo.chars().count(), MAX_RENGLON);
        assert!(largo.ends_with("ñ…"), "{largo}");
        leida(&mut f, revision, titulo(""));
        assert_eq!(visto(&f), "#7");
    }

    #[test]
    fn offline_says_how_old_it_is_and_retries() {
        let (base, pedidos) = servidor_rutas(github_del_fondo);
        let t = token();
        let cred = Some((&t, "ana"));
        let (mut d, rx) = datos("http://127.0.0.1:9");
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let accion = |d: &mut Datos| {
            d.panel_enviado.clear();
            d.fondo(None, None, Some("ana"), SystemTime::now())
                .into_iter()
                .find_map(|m| match m {
                    FromPlugin::ProjectSection { rows, action, .. } => Some((rows, action)),
                    _ => None,
                })
                .expect("la sección")
        };
        let reintentar = |dice: &str| Some((dice.to_owned(), "seccion:reintentar:o/r".to_owned()));
        // Nunca contestó: no hay nada de lo que decir la edad.
        assert_eq!(
            accion(&mut d),
            (
                vec![nota("No hay conexión.", Tone::Dim)],
                reintentar("Reintentar")
            )
        );
        // «Reintentar» vuelve a pedir ya, sin esperar al minuto, y quita el aviso mientras contesta.
        d.api = base;
        d.clic("seccion:reintentar:o/r", cred);
        assert_eq!(accion(&mut d).0, [nota("Leyendo GitHub…", Tone::Dim)]);
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos_de(&pedidos).len(), 3);
        let del_318 = item(
            "f:revision:318",
            "#318 Recibos por vendedor",
            "espera tu revisión",
            Tone::Ink,
        );
        assert_eq!(
            accion(&mut d),
            (
                vec![del_318.clone()],
                Some(("Ver todos".into(), "ver:todos".into()))
            )
        );
        // Se va la red: lo leído se queda, y se dice de cuándo es.
        d.api = "http://127.0.0.1:9".into();
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let g = d.guardados.values_mut().next().unwrap();
        assert!(g.fondo.leido_en.is_some());
        g.fondo.leido_en = Some(SystemTime::now() - Duration::from_secs(12 * 60 + 5));
        assert_eq!(
            accion(&mut d),
            (
                vec![
                    del_318,
                    nota("No hay conexión. Lo último es de hace 12 min.", Tone::Dim)
                ],
                reintentar("Reintentar")
            )
        );
        // Con menos de un minuto no se dice: otra lista acaba de contestar.
        let g = d.guardados.values_mut().next().unwrap();
        let antes = g.fondo.leido_en;
        g.fondo.leido_en = Some(SystemTime::now() - Duration::from_secs(50));
        assert_eq!(accion(&mut d).0[1], nota("No hay conexión.", Tone::Dim));
        d.guardados.values_mut().next().unwrap().fondo.leido_en = antes;
        d.lang = "en";
        let (rows, action) = accion(&mut d);
        assert_eq!(
            rows[1],
            nota("No connection. Last updated 12 min ago.", Tone::Dim)
        );
        assert_eq!(action, reintentar("Retry"));
    }

    #[test]
    fn a_row_opens_the_layer_on_its_pr_or_issue() {
        let (mut d, _rx) = datos("http://127.0.0.1:9");
        let otro = || Repo {
            name: "otro".into(),
            ..repo()
        };
        d.poner_repo(Some(repo()));
        // Con el foco en el repo del renglón: su filtro y su número. Da igual qué proyecto se asomó al último: ninguno,
        // el mismo u otro.
        let asomados = [None, Some(repo()), Some(otro())];
        for asomado in asomados.clone() {
            d.proyecto = asomado.map(|r| ("/tmp/r".into(), Some(r), Vec::new()));
            d.elegidos = (None, None);
            assert_eq!(d.ver("ver:o/r:f:prs:2151"), Some(Pestana::Prs));
            assert_eq!(d.filtros, (Filtro::TodosPr, Filtro::Asignados));
            assert_eq!(d.elegidos, (Some(2151), None));
            assert_eq!(d.ver("ver:o/r:f:asignados:2148"), Some(Pestana::Issues));
            assert_eq!(d.elegidos, (Some(2151), Some(2148)));
        }
        // Con el foco en otro, ese número sería de otro PR: solo su pestaña.
        d.poner_repo(Some(otro()));
        for asomado in asomados {
            d.proyecto = asomado.map(|r| ("/tmp/r".into(), Some(r), Vec::new()));
            d.elegidos = (Some(1), Some(2));
            assert_eq!(d.ver("ver:o/r:f:revision:2151"), Some(Pestana::Prs));
            assert_eq!(d.filtros.0, Filtro::TodosPr);
            assert_eq!(d.ver("ver:o/r:f:asignados:2148"), Some(Pestana::Issues));
            assert_eq!(d.elegidos, (Some(1), Some(2)));
        }
        // Sin repo en el foco, tampoco.
        d.poner_repo(None);
        d.elegidos = (None, None);
        assert_eq!(d.ver("ver:o/r:f:prs:2151"), Some(Pestana::Prs));
        assert_eq!(d.elegidos, (None, None));
        // Uno que no es de un renglón, nada.
        for b in [
            "pr:7",
            "ver:o/r:f:nada:7",
            "ver:o/r:f:prs:x",
            "ver:f:prs:7",
            "ver:7",
        ] {
            assert_eq!(d.ver(b), None, "{b}");
        }
    }

    #[test]
    fn a_choice_does_not_move_to_another_repo() {
        let (mut d, _rx) = datos("http://127.0.0.1:9");
        d.poner_repo(Some(repo()));
        d.ver("ver:o/r:f:prs:2151");
        // Otro checkout del mismo repo la conserva.
        let mut wt = repo();
        wt.root = "/w/r-portadas".into();
        d.poner_repo(Some(wt));
        assert_eq!(d.elegidos.0, Some(2151));
        // El foco pasó a otro repo, que también puede tener un #2151.
        let mut otro = repo();
        otro.name = "otro".into();
        d.poner_repo(Some(otro));
        assert_eq!(d.elegidos, (None, None));
    }

    #[test]
    fn see_all_shows_every_pr() {
        let (mut d, _rx) = datos("http://127.0.0.1:9");
        d.poner_repo(Some(repo()));
        assert_eq!(d.filtros.0, Filtro::Revision);
        assert_eq!(d.ver("ver:todos"), Some(Pestana::Prs));
        assert_eq!(d.filtros.0, Filtro::TodosPr);
    }

    #[test]
    fn retry_is_for_the_repo_of_its_panel() {
        let t = token();
        let cred = Some((&t, "ana"));
        // El panel fijo es de uno y el puntero pasó por la cara del otro, en los dos sentidos.
        for (fijo, asomado) in [("r", "otro"), ("otro", "r")] {
            let (base, pedidos) = servidor_rutas(|ruta| {
                let cuerpo = if ruta.starts_with("/search/") {
                    r#"{"items":[{"number":2151,"title":"El mismo"}]}"#
                } else {
                    "[]"
                };
                ("HTTP/1.1 200 OK".into(), cuerpo.into())
            });
            let (mut d, rx) = datos("http://127.0.0.1:9");
            for name in [fijo, asomado] {
                let root = PathBuf::from(format!("/tmp/{name}"));
                d.proyecto_pedido = Some(root.clone());
                let llegada = Llegada::Proyecto {
                    root: root.clone(),
                    repo: Some(Repo {
                        root,
                        owner: "o".into(),
                        name: name.into(),
                    }),
                    dirs: Vec::new(),
                    ramas: Vec::new(),
                };
                d.aplicar(llegada, cred);
                aplicar_todo(&mut d, &rx);
            }
            d.api = base;
            d.panel_enviado.clear();
            d.clic(&format!("seccion:reintentar:o/{fijo}"), cred);
            aplicar_todo(&mut d, &rx);
            let rutas = pedidos_de(&pedidos);
            assert_eq!(rutas.len(), 3, "{rutas:?}");
            let del_fijo = |r: &str| r.contains(&format!("o/{fijo}"));
            assert!(rutas.iter().all(|(r, _)| del_fijo(r)), "{rutas:?}");
            // Y su sección vuelve a su panel, con el botón de su repo.
            let vistos = d.fondo(None, None, Some("ana"), SystemTime::now());
            let boton = vistos.iter().find_map(|m| match m {
                FromPlugin::ProjectSection { root, rows, .. } if root.ends_with(fijo) => {
                    match &rows[..] {
                        [Row::Item { button, .. }] => button.clone(),
                        _ => None,
                    }
                }
                _ => None,
            });
            assert_eq!(boton, Some(format!("ver:o/{fijo}:f:revision:2151")));
        }
    }

    #[test]
    fn a_limit_after_reading_is_said() {
        let t = token();
        let cred = Some((&t, "ana"));
        let limite = |status: &str| (status.to_owned(), r#"{"message":"no"}"#.to_owned());
        // Leído y luego 429; y leído, un 502 y luego 429.
        for antes in [None, Some("HTTP/1.1 502 Bad Gateway")] {
            let (bien, _p) = servidor_rutas(github_del_fondo);
            let (mut d, rx) = datos(&bien);
            con_proyecto(&mut d);
            let mut servidores = vec![bien.clone()];
            for status in antes
                .into_iter()
                .chain(["HTTP/1.1 429 Too Many Requests\r\nretry-after: 600"])
            {
                servidores.push(servidor_rutas(move |_| limite(status)).0);
            }
            for base in servidores {
                pasa_un_minuto(&mut d);
                d.api = base;
                d.pedir_fondo(cred);
                aplicar_todo(&mut d, &rx);
            }
            d.panel_enviado.clear();
            let vistos = d.fondo(None, None, Some("ana"), SystemTime::now());
            let Some(FromPlugin::ProjectSection { rows, action, .. }) = vistos.first() else {
                panic!("{vistos:?}")
            };
            let dice = t_limite(d.limite.expect("el límite"));
            assert!(matches!(rows[0], Row::Item { .. }), "{rows:?}");
            assert_eq!(rows[1..], [nota(&dice, Tone::Amber)], "{antes:?}");
            assert_eq!(action, &Some(("Ver todos".into(), "ver:todos".into())));
            // Con la siguiente respuesta se va.
            d.limite = None;
            d.api = bien;
            pasa_un_minuto(&mut d);
            d.pedir_fondo(cred);
            aplicar_todo(&mut d, &rx);
            assert_eq!(la_seccion(&mut d).0.len(), 1);
        }
    }

    fn t_limite(hasta: SystemTime) -> String {
        format!("Límite de GitHub. Vuelve a las {}.", hora_local(hasta))
    }

    #[test]
    fn the_project_section_and_summary() {
        let mut f = como_el_boceto();
        let root = PathBuf::from("/w/r");
        let (main, vendedores, pr316) = (
            rama("main", "m1"),
            rama("feat/vendedores", "x"),
            rama("pr/316", "y"),
        );
        let ramas = [&main, &vendedores, &pr316];
        // Sin nada leído de las listas, «Leyendo GitHub…» y sin renglón en el resumen.
        let vacio = Fondo::default();
        let FromPlugin::ProjectSection { rows, summary, .. } =
            seccion(&vacio, &repo(), root.clone(), "ana", &ramas, None, "es")
        else {
            panic!()
        };
        assert_eq!(rows, [nota("Leyendo GitHub…", Tone::Dim)]);
        assert_eq!(summary, None);

        leida(
            &mut f,
            Filtro::Revision.ruta(&repo(), "ana"),
            json!({"total_count": 2, "items": [{"number": 318, "title": "Recibos"}, {"number": 309, "title": "QR"}]}),
        );
        leida(
            &mut f,
            Filtro::Asignados.ruta(&repo(), "ana"),
            json!([{"number": 304, "title": "Reembolsos", "labels": []}]),
        );
        assert_eq!(
            seccion(&f, &repo(), root.clone(), "ana", &ramas, None, "es"),
            FromPlugin::ProjectSection {
                root: root.clone(),
                id: "github".into(),
                slot: Slot::Middle,
                title: "GitHub".into(),
                summary: Some(Summary {
                    text: "GitHub".into(),
                    note: "2 PR esperan · CI falla en 1".into(),
                    tone: Tone::Rust,
                }),
                rows: vec![
                    item("f:prs:316", "#316 PR 316", "CI falla", Tone::Rust),
                    item(
                        "f:revision:318",
                        "#318 Recibos",
                        "espera tu revisión",
                        Tone::Ink
                    ),
                    item("f:revision:309", "#309 QR", "espera tu revisión", Tone::Ink),
                ],
                action: Some(("Ver todos".into(), "ver:todos".into())),
            }
        );
        // En inglés, y sin nada pendiente: el resumen dice cuántos PR hay abiertos, en tinta.
        f.leidas.remove(&Filtro::Revision.ruta(&repo(), "ana"));
        let FromPlugin::ProjectSection { rows, summary, .. } =
            seccion(&f, &repo(), root.clone(), "ana", &[&main], None, "en")
        else {
            panic!()
        };
        assert_eq!(
            rows,
            [item(
                "f:asignados:304",
                "#304 Reembolsos",
                "yours",
                Tone::Dim
            )]
        );
        assert_eq!(
            summary,
            Some(Summary {
                text: "GitHub".into(),
                note: "3 open PRs".into(),
                tone: Tone::Ink,
            })
        );
        // Sin sesión, solo «Vincular en Ajustes».
        let FromPlugin::ProjectSection { rows, summary, .. } = sin_vincular(root, "es") else {
            panic!()
        };
        assert_eq!(rows, [nota("Vincular en Ajustes", Tone::Dim)]);
        assert_eq!(summary.map(|s| s.note), Some("Vincular en Ajustes".into()));
    }

    #[test]
    fn worktree_badges_match_their_branch() {
        let f = como_el_boceto();
        let root = PathBuf::from("/w/r");
        let dirs = [
            // `main` se llama como la rama del PR #300 de un fork, que no es suya: solo su CI.
            (root.clone(), rama("main", "m1")),
            ("/w/r-vendedores".into(), rama("feat/vendedores", "x")),
            // La que trajo «Revisar en worktree».
            ("/w/r-316".into(), rama("pr/316", "y")),
            // Una rama sin PR y sin CI: sin insignia.
            ("/w/r-nada".into(), rama("feat/nada", "z")),
        ];
        let dirs: Vec<(PathBuf, &Rama)> = dirs.iter().map(|(d, r)| (d.clone(), r)).collect();
        assert_eq!(
            insignias(&f, &repo(), root.clone(), "ana", &dirs, "es"),
            FromPlugin::WorktreeBadges {
                root: root.clone(),
                badges: vec![
                    ("/w/r".into(), "CI pasa".into(), Tone::Green),
                    (
                        "/w/r-vendedores".into(),
                        "PR #321 · CI pasa".into(),
                        Tone::Green
                    ),
                    ("/w/r-316".into(), "PR #316 · CI falla".into(), Tone::Rust),
                ],
            }
        );
        // En inglés, y una CI que corre: el PR en tinta y la CI tenue.
        let mut f = f;
        checks_de_ci(&mut f, "c321", json!([run("tests", "queued", None)]));
        let FromPlugin::WorktreeBadges { badges, .. } =
            insignias(&f, &repo(), root, "ana", &dirs[1..2], "en")
        else {
            panic!()
        };
        assert_eq!(
            badges,
            [(
                "/w/r-vendedores".into(),
                "PR #321 · CI running".into(),
                Tone::Dim
            )]
        );
    }
    /// Las rutas de los pedidos que llegaron, y si cada uno llevó `If-None-Match`.
    fn pedidos_de(pedidos: &Receiver<String>) -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = pedidos
            .try_iter()
            .map(|p| {
                let ruta = p.split(' ').nth(1).unwrap_or("").to_string();
                (ruta, p.contains("if-none-match: \"e\"\r\n"))
            })
            .collect();
        v.sort();
        v
    }

    /// Como si hubiera pasado un minuto desde cada pedido del fondo.
    fn pasa_un_minuto(d: &mut Datos) {
        pasa(d, FONDO);
    }

    /// Como si hubiera pasado `cuanto` desde cada pedido del fondo.
    fn pasa(d: &mut Datos, cuanto: Duration) {
        for g in d.guardados.values_mut() {
            for t in g.fondo.pedidas.values_mut() {
                *t -= cuanto;
            }
        }
    }

    /// El proyecto `o/r` en `/tmp/r`, sin carpetas, como si ya hubiera vuelto su lectura.
    fn con_proyecto(d: &mut Datos) -> PathBuf {
        let root = PathBuf::from("/tmp/r");
        d.proyecto_pedido = Some(root.clone());
        d.proyecto = Some((root.clone(), Some(repo()), Vec::new()));
        root
    }

    /// Las secciones que manda `d` sin el pie: sus renglones y su resumen.
    fn la_seccion(d: &mut Datos) -> (Vec<Row>, Option<Summary>) {
        d.panel_enviado.clear();
        d.fondo(None, None, Some("ana"), SystemTime::now())
            .into_iter()
            .find_map(|m| match m {
                FromPlugin::ProjectSection { rows, summary, .. } => Some((rows, summary)),
                _ => None,
            })
            .expect("la sección")
    }

    #[test]
    fn the_section_says_what_went_wrong() {
        let t = token();
        let cred = Some((&t, "ana"));
        let resumen = |note: &str, tone: Tone| {
            Some(Summary {
                text: "GitHub".into(),
                note: note.into(),
                tone,
            })
        };
        // Sin red al arrancar: lo dice, y no «Leyendo GitHub…» para siempre. La capa no se entera.
        let (mut d, rx) = datos("http://127.0.0.1:9");
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(
            la_seccion(&mut d),
            (
                vec![nota("No hay conexión.", Tone::Dim)],
                resumen("Sin red", Tone::Dim)
            )
        );
        assert!(d.fallos.is_empty());
        // Un token que no ve el repo (404): lo dice, en óxido, y esas listas no se vuelven a pedir.
        let (base, p404) = servidor_rutas(|_| {
            (
                "HTTP/1.1 404 Not Found".into(),
                r#"{"message":"Not Found"}"#.into(),
            )
        });
        let (mut d, rx) = datos(&base);
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(
            la_seccion(&mut d),
            (
                vec![nota("Este token no ve o/r", Tone::Rust)],
                resumen("Este token no ve o/r", Tone::Rust)
            )
        );
        assert!(d.fallos.is_empty());
        assert_eq!(pedidos_de(&p404).len(), 3);
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert!(pedidos_de(&p404).is_empty());
        // «Reintentar» en la capa las vuelve a pedir.
        d.abrir(Pestana::Prs);
        d.clic(super::super::capa::REINTENTAR, cred);
        d.cerrar();
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert!(!pedidos_de(&p404).is_empty());
        // Un 5xx: «GitHub no contestó», en óxido, y se vuelve a pedir a su ritmo.
        let (base, p502) = servidor_rutas(|_| ("HTTP/1.1 502 Bad Gateway".into(), String::new()));
        let (mut d, rx) = datos(&base);
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(
            la_seccion(&mut d),
            (
                vec![nota("GitHub no contestó", Tone::Rust)],
                resumen("GitHub no contestó", Tone::Rust)
            )
        );
        assert!(d.fallos.is_empty());
        pasa_un_minuto(&mut d);
        pedidos_de(&p502);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos_de(&p502).len(), 3);
        // Con algo ya leído, lo leído se queda y el aviso va debajo. Al volver la red, se va.
        let (base, _p) = servidor_rutas(github_del_fondo);
        d.api = base;
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let (rows, _) = la_seccion(&mut d);
        assert!(
            !rows.iter().any(|r| matches!(r, Row::Note { .. })),
            "{rows:?}"
        );
        d.api = "http://127.0.0.1:9".into();
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let (rows, summary) = la_seccion(&mut d);
        assert!(matches!(&rows[0], Row::Item { .. }), "{rows:?}");
        assert_eq!(rows.last(), Some(&nota("No hay conexión.", Tone::Dim)));
        assert_eq!(summary.map(|s| s.text), Some("GitHub".into()));
        // Una org que no aprobó la app: el aviso de la capa y «Pedir aprobación», cuyo clic es el de la capa.
        let restringida = serde_json::json!({
            "message": "Although you appear to have the correct authorization credentials, the `o` organization has \
                enabled OAuth App access restrictions, meaning that data access to third-parties is limited."
        })
        .to_string();
        let (base, _p) =
            servidor_rutas(move |_| ("HTTP/1.1 403 Forbidden".into(), restringida.clone()));
        let (mut d, rx) = datos(&base);
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        let pide: Vec<_> = aplicar_todo(&mut d, &rx);
        assert!(
            pide.iter()
                .any(|p| matches!(p, super::super::Pide::Aprobacion { .. })),
            "{pide:?}"
        );
        let (rows, summary) = la_seccion(&mut d);
        assert_eq!(rows[0], nota("o todavía no aprueba la app", Tone::Amber));
        assert!(matches!(&rows[1], Row::Step { what, button: Some(b), .. }
            if what == "Pedir aprobación" && b == APROBACION));
        assert_eq!(summary, resumen("o todavía no aprueba la app", Tone::Amber));
        assert!(d.fallos.is_empty());
    }

    #[test]
    fn a_pin_outlasts_a_slow_reread() {
        // La app vuelve a mandar el `ProjectOpened` fijado cada 30 s (`RELEER`), pero solo cuando termina de leer el
        // panel, que puede tardar: lo fijado vale 45 s y no se vence entre uno y otro (R-38).
        let (base, _) = servidor_rutas(github_del_fondo);
        let (mut d, _rx) = datos(&base);
        let antes = Instant::now();
        d.abrir_proyecto("/tmp/r".into(), Vec::new(), true);
        let despues = Instant::now();
        let (_, hasta) = d.fijado.clone().expect("fijado");
        assert!(hasta >= antes + Duration::from_secs(45));
        assert!(hasta <= despues + Duration::from_secs(45));
    }

    #[test]
    fn a_pinned_panel_polls_every_5_s() {
        let (base, pedidos) = servidor_rutas(github_del_fondo);
        let t = token();
        let cred = Some((&t, "ana"));
        // Asomado (sin fijar), nada cambia de ritmo.
        let (mut d, rx) = datos(&base);
        d.abrir_proyecto("/tmp/r".into(), Vec::new(), false);
        assert!(d.fijado.is_none());
        drop((d, rx));
        let (mut d, rx) = datos(&base);
        d.abrir_proyecto("/tmp/r".into(), Vec::new(), true);
        // El hilo lee el repo de verdad; aquí el proyecto se pone a mano.
        let _ = rx.recv_timeout(Duration::from_secs(5));
        con_proyecto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let primeros = pedidos_de(&pedidos);
        assert_eq!(primeros.len(), 3, "{primeros:?}");
        // Fijado, a los 5 s vuelve a pedir, con sus `ETag`, menos la búsqueda, que va cada minuto.
        pasa(&mut d, FIJO);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let otra = pedidos_de(&pedidos);
        assert_eq!(otra.len(), 2, "{otra:?}");
        assert!(otra.iter().all(|(_, etag)| *etag), "{otra:?}");
        assert!(
            !otra.iter().any(|(r, _)| r.starts_with("/search/")),
            "{otra:?}"
        );
        // Pasados 45 s sin otro `ProjectOpened` fijado, vuelve a 60 s.
        d.fijado.as_mut().unwrap().1 = Instant::now() - Duration::from_secs(1);
        pasa(&mut d, FIJO);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert!(pedidos_de(&pedidos).is_empty());
        pasa(&mut d, FONDO);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos_de(&pedidos).len(), 3);
        // Otro `ProjectOpened` fijado lo vuelve a apurar.
        d.abrir_proyecto("/tmp/r".into(), Vec::new(), true);
        let _ = rx.recv_timeout(Duration::from_secs(5));
        con_proyecto(&mut d);
        pasa(&mut d, FIJO);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos_de(&pedidos).len(), 2);
    }

    #[test]
    fn the_background_poll_asks_once_a_minute() {
        let (base, pedidos) = servidor_rutas(github_del_fondo);
        let (mut d, rx) = datos(&base);
        let t = token();
        let cred = Some((&t, "ana"));
        let dir = PathBuf::from("/tmp/r");
        let rama = Rama {
            nombre: Some("feat/vendedores".into()),
            sha: "local".into(),
        };
        d.poner_foco(dir.clone(), Some(rama));
        let reloj = SystemTime::now();
        // Sin sesión, nada se pide y nada se muestra.
        d.pedir_fondo(None);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(d.fondo(Some("p"), Some(&dir), None, reloj).is_empty());
        // Con sesión: lo que esperan de ti, los abiertos y, ya con ellos, la CI de la cabeza del PR de la rama.
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let revision = Filtro::Revision.ruta(&repo(), "ana");
        let abiertos = Filtro::TodosPr.ruta(&repo(), "ana");
        let checks = ruta_checks("o/r", "c321");
        let mut primeros = vec![
            (revision.clone(), false),
            (abiertos.clone(), false),
            (checks.clone(), false),
        ];
        primeros.sort();
        assert_eq!(pedidos_de(&pedidos), primeros);
        assert_eq!(
            d.fondo(Some("p"), Some(&dir), Some("ana"), reloj),
            [FromPlugin::Status {
                pane: "p".into(),
                fields: vec![
                    Field::Text {
                        text: "CI falla · lint".into(),
                        tone: Tone::Rust,
                        pill: false,
                        icon: Some("x-circle".into()),
                        keep: 4
                    },
                    Field::Event {
                        state: Some(tsuba_plugin::RunState::Blocked),
                        text: "PR #318 espera tu revisión".into(),
                        time: hora_local(reloj),
                        button: "github-prs".into(),
                        agent: String::new(),
                        since: epoca(reloj),
                        kind: BlockedKind::None,
                    },
                ],
            }]
        );
        // Lo mismo no se vuelve a mandar, y antes del minuto no se vuelve a pedir.
        assert!(
            d.fondo(Some("p"), Some(&dir), Some("ana"), reloj)
                .is_empty()
        );
        d.pedir_fondo(cred);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        assert!(pedidos_de(&pedidos).is_empty());
        // Pasado el minuto, otra vez, con su `ETag`.
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let mut con_etag = vec![
            (revision.clone(), true),
            (abiertos.clone(), true),
            (checks.clone(), true),
        ];
        con_etag.sort();
        assert_eq!(pedidos_de(&pedidos), con_etag);
        // Con la capa abierta en «Esperan tu revisión», su sondeo lee esa lista: el fondo no la repite.
        pasa_un_minuto(&mut d);
        d.abrir(Pestana::Prs);
        d.pedir(cred, true);
        aplicar_todo(&mut d, &rx);
        let de_la_capa = pedidos_de(&pedidos);
        assert!(
            de_la_capa.contains(&(revision.clone(), false)),
            "{de_la_capa:?}"
        );
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let del_fondo = pedidos_de(&pedidos);
        assert!(
            !del_fondo.iter().any(|(r, _)| *r == revision),
            "{del_fondo:?}"
        );
        // Otra cuenta: lo que vuelva de la anterior se descarta y el pie se vacía hasta que llegue lo de la nueva.
        d.cerrar();
        pasa_un_minuto(&mut d);
        d.pedir_fondo(cred);
        d.olvidar();
        let llegadas: Vec<Llegada> = rx.try_iter().collect();
        thread::sleep(Duration::from_millis(300));
        for ll in llegadas.into_iter().chain(rx.try_iter()) {
            if matches!(ll, Llegada::Fondo { .. }) {
                d.aplicar(ll, None);
            }
        }
        assert!(d.guardados.values().all(|g| g.fondo.leidas.is_empty()));
        assert_eq!(
            d.fondo(Some("p"), Some(&dir), Some("ana"), reloj),
            [FromPlugin::Status {
                pane: "p".into(),
                fields: Vec::new()
            }]
        );
    }

    #[test]
    fn the_project_panel_gets_its_section_and_badges() {
        let (base, _pedidos) = servidor_rutas(github_del_fondo);
        let (mut d, rx) = datos(&base);
        let t = token();
        let root = std::env::temp_dir().join(format!("tsuba-github-fondo-{}", std::process::id()));
        let wt = root.with_file_name(format!("tsuba-github-fondo-wt-{}", std::process::id()));
        for dir in [&root, &wt] {
            let _ = std::fs::remove_dir_all(dir);
        }
        std::fs::create_dir_all(&root).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let ok = repo::git(dir)
                .args(args)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&root, &["init", "-q", "-b", "main"]);
        git(
            &root,
            &["remote", "add", "origin", "git@github.com:o/r.git"],
        );
        git(
            &root,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "uno",
            ],
        );
        let wt_s = wt.to_str().unwrap();
        git(
            &root,
            &["worktree", "add", "-q", "-b", "feat/vendedores", wt_s],
        );
        d.abrir_proyecto(root.clone(), vec![root.clone(), wt.clone()], false);
        // El hilo que lee el repo no tiene llave en `encurso`: `aplicar_todo` no lo espera.
        let proyecto = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("el hilo no leyó el repo");
        d.aplicar(proyecto, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let vistos = d.fondo(None, None, Some("ana"), SystemTime::now());
        let seccion = vistos.iter().rev().find_map(|m| match m {
            FromPlugin::ProjectSection {
                root: r, summary, ..
            } if *r == root => summary.clone(),
            _ => None,
        });
        assert_eq!(
            seccion,
            Some(tsuba_plugin::Summary {
                text: "GitHub".into(),
                note: "1 PR espera · CI falla en 1".into(),
                tone: Tone::Rust,
            })
        );
        let insignias = vistos.iter().rev().find_map(|m| match m {
            FromPlugin::WorktreeBadges { root: r, badges } if *r == root => Some(badges.clone()),
            _ => None,
        });
        assert_eq!(
            insignias,
            Some(vec![(wt.clone(), "PR #321 · CI falla".into(), Tone::Rust)])
        );
        // Sin sesión: «Vincular en Ajustes» y sin insignias.
        let sin = d.fondo(None, None, None, SystemTime::now());
        assert!(sin.iter().any(|m| matches!(m, FromPlugin::ProjectSection { rows, .. }
            if rows == &[tsuba_plugin::Row::Note { text: "Vincular en Ajustes".into(), tone: Tone::Dim }])));
        assert!(sin.contains(&FromPlugin::WorktreeBadges {
            root: root.clone(),
            badges: Vec::new()
        }));
        // El worktree cambia de rama sin que cambie la carpeta: el siguiente tic del fondo lo ve.
        let con_sesion = d.fondo(None, None, Some("ana"), SystemTime::now());
        assert!(
            con_sesion.iter().any(
                |m| matches!(m, FromPlugin::WorktreeBadges { badges, .. } if badges.len() == 1)
            )
        );
        git(&wt, &["checkout", "-q", "-b", "otra"]);
        d.aplicar(Llegada::TicFondo, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let badges = d
            .fondo(None, None, Some("ana"), SystemTime::now())
            .into_iter()
            .find_map(|m| match m {
                FromPlugin::WorktreeBadges { badges, .. } => Some(badges),
                _ => None,
            });
        assert_eq!(badges, Some(Vec::new()));
        for dir in [&root, &wt] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
