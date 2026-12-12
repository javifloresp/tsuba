//! Lo que contesta GitHub, ya leído: PR, issues, su CI y sus revisiones, y lo guardado de cada repo (G4, G5).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::acciones::Eleccion;
use crate::repo::Repo;

/// Las palabras con las que un PR cierra un issue en GitHub.
pub(super) const CIERRA: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// Una de las dos pestañas de la capa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pestana {
    Prs,
    Issues,
}

impl Pestana {
    /// La pestaña que abre un atajo: `github-prs` o `github-issues`.
    pub fn del_atajo(name: &str) -> Option<Pestana> {
        match name {
            "github-prs" => Some(Pestana::Prs),
            "github-issues" => Some(Pestana::Issues),
            _ => None,
        }
    }

    pub(super) fn del_boton(button: &str) -> Option<Pestana> {
        match button {
            "tab:prs" => Some(Pestana::Prs),
            "tab:issues" => Some(Pestana::Issues),
            _ => None,
        }
    }
}

/// Un filtro de la lista. Los tres primeros son de PR y los otros, de issues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filtro {
    Revision,
    Tuyos,
    TodosPr,
    Asignados,
    SinAsignar,
    TodosIssues,
}

impl Filtro {
    pub(super) const PRS: [Filtro; 3] = [Filtro::Revision, Filtro::Tuyos, Filtro::TodosPr];
    pub(super) const ISSUES: [Filtro; 3] =
        [Filtro::Asignados, Filtro::SinAsignar, Filtro::TodosIssues];

    pub(super) fn de(pestana: Pestana) -> [Filtro; 3] {
        match pestana {
            Pestana::Prs => Filtro::PRS,
            Pestana::Issues => Filtro::ISSUES,
        }
    }

    pub(super) fn pestana(self) -> Pestana {
        if Filtro::PRS.contains(&self) {
            Pestana::Prs
        } else {
            Pestana::Issues
        }
    }

    /// Su chip, en `lang`.
    pub(super) fn texto(self, lang: &str) -> &'static str {
        let clave = match self {
            Filtro::Revision => "esperan-revision",
            Filtro::Tuyos => "tuyos",
            Filtro::Asignados => "asignados",
            Filtro::SinAsignar => "sin-asignar",
            Filtro::TodosPr | Filtro::TodosIssues => "todos",
        };
        crate::idioma::t(lang, clave)
    }

    pub(super) fn boton(self) -> &'static str {
        match self {
            Filtro::Revision => "f:revision",
            Filtro::Tuyos => "f:tuyos",
            Filtro::TodosPr => "f:prs",
            Filtro::Asignados => "f:asignados",
            Filtro::SinAsignar => "f:sin-asignar",
            Filtro::TodosIssues => "f:issues",
        }
    }

    /// La cuota que gasta su lista: los filtros de PR que no son «Todos» son búsquedas.
    pub(super) fn cuota(self) -> crate::api::Cuota {
        match self {
            Filtro::Revision | Filtro::Tuyos => crate::api::Cuota::Search,
            _ => crate::api::Cuota::Core,
        }
    }

    /// La ruta de su lista (G5), con `per_page=50`. `login` es el de la sesión: la API de issues documenta un login,
    /// `none` o `*` («con alguien asignado») en `assignee`, así que «Asignados a ti» va con el login y «Todos», sin
    /// `assignee`.
    pub fn ruta(self, repo: &Repo, login: &str) -> String {
        let (o, r) = (&repo.owner, &repo.name);
        let busca = |quien: &str| {
            format!("/search/issues?q=is:pr+is:open+{quien}+repo:{o}/{r}&per_page=50")
        };
        let issues = |filtro: &str| format!("/repos/{o}/{r}/issues?state=open{filtro}&per_page=50");
        match self {
            Filtro::Revision => busca("review-requested:@me"),
            Filtro::Tuyos => busca("author:@me"),
            Filtro::TodosPr => format!("/repos/{o}/{r}/pulls?state=open&per_page=50"),
            Filtro::Asignados => issues(&format!("&assignee={login}")),
            Filtro::SinAsignar => issues("&assignee=none"),
            Filtro::TodosIssues => issues(""),
        }
    }
}

/// Un PR. `ci`, `added` y `removed` salen de lo de su renglón o de su detalle (`detalle`), y `review`, de su detalle;
/// hasta que llegan, valen `Nada` y 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Pr {
    pub number: u32,
    pub title: String,
    pub author: String,
    /// Cuándo se abrió: la antigüedad se calcula al dibujar, para que no se quede vieja con los 304.
    pub creado: SystemTime,
    pub added: u32,
    pub removed: u32,
    pub ci: Ci,
    pub review: Review,
    pub head: String,
    pub base: String,
    pub body: String,
    pub detalle: Option<Detalle>,
    /// Cuándo se pidió por última vez lo de su renglón (o su detalle): el ciclo de renglones vuelve a pedirlo pasado
    /// `RENGLON` (R-22).
    pub pedido: Option<Instant>,
}

/// Lo que el detalle de un PR trae además de la lista.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detalle {
    /// El commit de la cabeza, para sus checks.
    pub sha: String,
    /// Cada check con su resultado.
    pub checks: Vec<(String, Ci)>,
    /// La última revisión de cada quien, con el `state` de GitHub.
    pub revisiones: Vec<(String, String)>,
    /// A quién se le pidió revisión y no ha revisado.
    pub pedidas: Vec<String>,
    /// `(archivo, +, −)`.
    pub archivos: Vec<(String, u32, u32)>,
    /// Cuántos commits trae, para el menú de fusionar.
    pub commits: u32,
    /// El `mergeable_state` de GitHub: `clean`, `dirty`, `blocked`… (R-8).
    pub estado: String,
    /// Si la rama es de este mismo repo y no de un fork: solo entonces se ofrece borrarla al fusionar.
    pub propia: bool,
    /// Si ya se leyeron sus revisiones. Lo de un renglón (R-22) trae el PR y sus checks, no sus revisiones: sin ellas no
    /// se sabe si faltan, y «Fusionar» espera.
    pub revisado: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ci {
    Pasa,
    /// El nombre del primer paso que falla.
    Falla(String),
    Corriendo,
    Nada,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Review {
    Aprobado,
    Pendiente,
    Nada,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub number: u32,
    pub title: String,
    pub labels: Vec<String>,
    pub creado: SystemTime,
    /// El PR que lo cierra, si está entre los PR guardados.
    pub pr: Option<u32>,
    pub body: String,
}

/// Cuándo se confirmó una lista: en el reloj monótono, para «sin red · lo de hace N min», y en el de pared, para el
/// `since` de «en vivo» (R-19). Los dos se leen juntos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leido {
    pub t: Instant,
    pub reloj: SystemTime,
}

impl Leido {
    pub fn ahora() -> Leido {
        Leido {
            t: Instant::now(),
            reloj: SystemTime::now(),
        }
    }
}

/// Lo guardado de un repo, solo en memoria (G4): cada lista con cuándo se confirmó por última vez y su total, el
/// `ETag` de cada ruta, y lo que las acciones necesitan saber o recordar.
#[derive(Default)]
pub struct Guardado {
    pub prs: Option<(Leido, Vec<Pr>, u32)>,
    pub issues: Option<(Leido, Vec<Issue>, u32)>,
    pub etags: HashMap<String, String>,
    /// `GET /repos/o/r`: la rama por omisión y los métodos de fusión que permite.
    pub info: Option<Value>,
    /// Si el árbol del checkout está limpio, para «Empezar aquí»; `None` mientras no se sabe.
    pub limpio: Option<bool>,
    /// Lo elegido en el menú de fusionar de cada PR.
    pub fusiones: HashMap<u32, Eleccion>,
    /// Lo que salió mal en la última acción de cada PR o issue: el botón y lo que pasó.
    pub avisos: HashMap<u32, (&'static str, String)>,
    /// Los PR que ya no están en la lista (otro filtro), con lo de su renglón, su detalle y cuándo se pidieron: si
    /// vuelven, vuelven con ello, y sus `ETag` siguen valiendo (R-22).
    pub vistos: HashMap<u32, Pr>,
    /// Los PR abiertos con revisión aprobada, de la búsqueda `review:approved` (R-25); `None` mientras no se lee.
    pub aprobados: Option<HashSet<u32>>,
    /// Cuándo se pidió esa búsqueda por última vez: se vuelve a pedir pasado `RENGLON`.
    pub aprobados_pedido: Option<Instant>,
    /// Lo que lee el sondeo de segundo plano para el pie, el panel del proyecto y los worktrees (G3).
    pub fondo: super::fondo::Fondo,
}

impl Guardado {
    /// El PR `n`, en la lista o entre los `vistos`: lo que vuelve de un pedido no se pierde si el filtro cambió.
    pub(super) fn pr_mut(&mut self, n: u32) -> Option<&mut Pr> {
        let en_lista = self
            .prs
            .as_mut()
            .and_then(|l| l.1.iter_mut().find(|p| p.number == n));
        en_lista.or_else(|| self.vistos.get_mut(&n))
    }

    /// Saca la lista de PR y guarda cada uno en `vistos`.
    pub(super) fn soltar_prs(&mut self) {
        if let Some((_, prs, _)) = self.prs.take() {
            self.vistos.extend(prs.into_iter().map(|p| (p.number, p)));
        }
    }

    pub(super) fn leido(&self, pestana: Pestana) -> Option<Leido> {
        match pestana {
            Pestana::Prs => self.prs.as_ref().map(|l| l.0),
            Pestana::Issues => self.issues.as_ref().map(|l| l.0),
        }
    }
}

pub(super) fn texto(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().into()
}

pub(super) fn numero(v: &Value, k: &str) -> u32 {
    v.get(k)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// El `login` de `v[k]`, como `user` o `head` → `ref`.
pub(super) fn de(v: &Value, k: &str, campo: &str) -> String {
    v.get(k).map(|o| texto(o, campo)).unwrap_or_default()
}

pub(super) fn arreglo(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Los PR de una lista: `GET /pulls` (un arreglo) o `GET /search/issues` (con `items`, sin rama).
pub fn prs(body: &Value) -> Vec<Pr> {
    arreglo(body.get("items").unwrap_or(body))
        .filter(|v| numero(v, "number") > 0)
        .map(|v| Pr {
            number: numero(v, "number"),
            title: texto(v, "title"),
            author: de(v, "user", "login"),
            creado: fecha(&texto(v, "created_at")),
            added: 0,
            removed: 0,
            ci: Ci::Nada,
            review: Review::Nada,
            head: de(v, "head", "ref"),
            base: de(v, "base", "ref"),
            body: texto(v, "body"),
            detalle: None,
            pedido: None,
        })
        .collect()
}

/// Los issues de `GET /issues`, sin los PR (los que traen `pull_request`).
pub fn issues(body: &Value) -> Vec<Issue> {
    arreglo(body)
        .filter(|v| v.get("pull_request").is_none() && numero(v, "number") > 0)
        .map(|v| Issue {
            number: numero(v, "number"),
            title: texto(v, "title"),
            labels: v
                .get("labels")
                .map(|l| arreglo(l).map(|l| texto(l, "name")).collect())
                .unwrap_or_default(),
            creado: fecha(&texto(v, "created_at")),
            pr: None,
            body: texto(v, "body"),
        })
        .collect()
}

/// Lo de `GET /pulls/{n}`: la rama, la base, los cambios y a quién se le pidió revisión.
pub(super) fn con_pull(p: &mut Pr, v: &Value) {
    p.title = texto(v, "title");
    p.author = de(v, "user", "login");
    p.body = texto(v, "body");
    p.head = de(v, "head", "ref");
    p.base = de(v, "base", "ref");
    p.added = numero(v, "additions");
    p.removed = numero(v, "deletions");
    let d = p.detalle.get_or_insert_default();
    let sha = de(v, "head", "sha");
    if sha != d.sha {
        // Una cabeza nueva: las revisiones que se leyeron eran de la anterior, y hasta leerlas otra vez no se sabe.
        d.revisado = false;
        p.review = Review::Nada;
    }
    d.sha = sha;
    d.pedidas = v
        .get("requested_reviewers")
        .map(|r| arreglo(r).map(|u| texto(u, "login")).collect())
        .unwrap_or_default();
    d.commits = numero(v, "commits");
    d.estado = texto(v, "mergeable_state");
    // La cabeza de un fork borrado viene sin `repo`: tampoco es propia.
    let repo = |lado: &str| v.get(lado).map(|l| de(l, "repo", "full_name"));
    d.propia = repo("head").is_some_and(|h| !h.is_empty()) && repo("head") == repo("base");
}

/// Cada check de `GET /commits/{sha}/check-runs`. Neutro u omitido cuenta como que pasa, como en GitHub.
pub(super) fn checks(v: &Value) -> Vec<(String, Ci)> {
    let runs = v.get("check_runs").unwrap_or(&Value::Null);
    arreglo(runs)
        .map(|run| {
            let nombre = texto(run, "name");
            let ci = if texto(run, "status") != "completed" {
                Ci::Corriendo
            } else {
                match texto(run, "conclusion").as_str() {
                    "success" | "neutral" | "skipped" => Ci::Pasa,
                    _ => Ci::Falla(nombre.clone()),
                }
            };
            (nombre, ci)
        })
        .collect()
}

/// La última revisión que cuenta de cada quien: un comentario no borra una aprobación, y una revisión descartada sí.
pub(super) fn revisiones(v: &Value) -> Vec<(String, String)> {
    let mut de_cada: Vec<(String, String)> = Vec::new();
    for r in arreglo(v) {
        let (quien, state) = (de(r, "user", "login"), texto(r, "state"));
        let ya = de_cada.iter().position(|(q, _)| *q == quien);
        match (state.as_str(), ya) {
            ("APPROVED" | "CHANGES_REQUESTED", Some(i)) => de_cada[i].1 = state,
            ("APPROVED" | "CHANGES_REQUESTED" | "COMMENTED", None) => de_cada.push((quien, state)),
            ("DISMISSED", Some(i)) => {
                de_cada.remove(i);
            }
            _ => {}
        }
    }
    de_cada
}

pub(super) fn archivos(v: &Value) -> Vec<(String, u32, u32)> {
    arreglo(v)
        .map(|f| {
            (
                texto(f, "filename"),
                numero(f, "additions"),
                numero(f, "deletions"),
            )
        })
        .collect()
}

/// La CI de todos los checks: el primero que falla manda; si no, uno que corre; sin checks, `Nada`.
pub fn ci(checks: &[(String, Ci)]) -> Ci {
    if let Some((_, falla)) = checks.iter().find(|(_, c)| matches!(c, Ci::Falla(_))) {
        return falla.clone();
    }
    if checks.iter().any(|(_, c)| *c == Ci::Corriendo) {
        Ci::Corriendo
    } else if checks.is_empty() {
        Ci::Nada
    } else {
        Ci::Pasa
    }
}

/// Las revisiones juntas: cambios pedidos o revisiones por dar dejan el PR pendiente, salvo que alguien ya aprobó.
pub fn review(d: &Detalle) -> Review {
    let hay = |state: &str| d.revisiones.iter().any(|(_, s)| s == state);
    if hay("CHANGES_REQUESTED") {
        Review::Pendiente
    } else if hay("APPROVED") {
        Review::Aprobado
    } else if d.pedidas.is_empty() {
        Review::Nada
    } else {
        Review::Pendiente
    }
}

/// Une cada issue con el PR que lo cierra, entre `prs`: el de su rama (`issue/<n>-…`, la de «Empezar») o uno cuya
/// descripción dice «Fixes #n» (o «closes», «resolves»…).
pub(super) fn enlazar(issues: &mut [Issue], prs: &[Pr]) {
    for i in issues {
        i.pr = prs.iter().find(|p| cierra(p, i.number)).map(|p| p.number);
    }
}

pub(super) fn cierra(p: &Pr, n: u32) -> bool {
    if p.head.starts_with(&format!("issue/{n}-")) {
        return true;
    }
    let marca = format!("#{n}");
    let palabras: Vec<String> = p.body.split_whitespace().map(str::to_lowercase).collect();
    palabras.windows(2).any(|w| {
        CIERRA.contains(&w[0].trim_end_matches(':'))
            && w[1].trim_end_matches(['.', ',', ';', ')']) == marca
    })
}

/// Una fecha ISO 8601 de GitHub, «2026-12-11T06:00:00Z». Una que no se entiende es ahora.
pub(super) fn fecha(texto: &str) -> SystemTime {
    let num = |r: std::ops::Range<usize>| texto.get(r).and_then(|s| s.parse::<i64>().ok());
    let partes = (|| {
        Some((
            num(0..4)?,
            num(5..7)?,
            num(8..10)?,
            num(11..13)?,
            num(14..16)?,
            num(17..19)?,
        ))
    })();
    let Some((y, m, d, h, mi, s)) = partes else {
        return SystemTime::now();
    };
    // Los días desde 1970 del calendario gregoriano (el `days_from_civil` de Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let dias = era * 146_097 + doe - 719_468;
    let secs = dias * 86_400 + h * 3600 + mi * 60 + s;
    u64::try_from(secs).map_or(UNIX_EPOCH, |s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Lo que el PR `viejo` ya sabía de su detalle pasa al nuevo de la lista: la lista no trae CI, revisiones ni cambios.
/// Cuándo se pidió pasa siempre, aunque no haya contestado: así no se vuelve a pedir antes de tiempo.
pub(super) fn llevar(nuevo: &mut Pr, viejo: &Pr) {
    nuevo.pedido = viejo.pedido;
    if viejo.detalle.is_none() {
        return;
    }
    nuevo.added = viejo.added;
    nuevo.removed = viejo.removed;
    nuevo.ci = viejo.ci.clone();
    nuevo.review = viejo.review;
    nuevo.detalle.clone_from(&viejo.detalle);
    if nuevo.head.is_empty() {
        nuevo.head.clone_from(&viejo.head);
        nuevo.base.clone_from(&viejo.base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datos::tests::{json, pr};

    #[test]
    fn issues_skip_pull_requests() {
        let lista = issues(&json("issues"));
        let numeros: Vec<u32> = lista.iter().map(|i| i.number).collect();
        assert_eq!(numeros, [304, 287]);
        assert_eq!(lista[0].labels, ["pagos", "prioridad alta"]);
        assert_eq!(lista[1].body, "");
        // Un PR cuya rama es la de un issue lo cierra.
        let mut lista = lista;
        enlazar(&mut lista, &prs(&json("pulls")));
        assert_eq!((lista[0].pr, lista[1].pr), (None, Some(316)));
        let mut cierra = pr(7);
        cierra.body = "Arregla el QR.\n\nFixes #304.".into();
        enlazar(&mut lista, &[cierra]);
        assert_eq!(lista[0].pr, Some(7));
    }

    #[test]
    fn dates_read_from_github() {
        assert_eq!(
            fecha("2026-12-11T06:00:00Z"),
            UNIX_EPOCH + Duration::from_secs(1_796_968_800)
        );
    }
}
