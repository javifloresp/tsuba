//! PR e issues del proyecto con foco (G3–G6): lo que se le pide a GitHub, lo guardado en memoria y cómo se dibuja en
//! la capa partida. Los pedidos y las acciones corren en hilos; el bucle de `main` aplica lo que vuelve y manda la capa
//! solo si cambió. Aquí, el controlador de la capa; en `github`, lo que contesta GitHub ya leído; en `capa`, el dibujo;
//! en `fondo`, el sondeo de segundo plano del pie, el panel del proyecto y los worktrees.

mod capa;
mod fondo;
pub(crate) mod github;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tsuba_plugin::{Anchor, Field, FromPlugin, Sheet};

use crate::idioma::t;

pub use self::capa::APROBACION;
use self::capa::{Carga, Estado, REINTENTAR, capa, elegido_de, no_esta, rama_base};
use self::fondo::{Fallo, REINTENTAR_SECCION, Respuesta};
pub use self::fondo::{SECCION, VER};
pub use self::github::Pestana;
use self::github::{
    Filtro, Guardado, Leido, archivos, checks, ci, con_pull, de, enlazar, issues, llevar, prs,
    review, revisiones,
};
use crate::acciones::{self, Metodo};
use crate::api::{Api, Cuota, Encurso, Guard, Resp, Secret};
use crate::repo::{Rama, Repo};

/// La capa: sus clics llegan con esta `layer`.
pub const CAPA: &str = "github";

/// Cada cuánto se vuelve a pedir lo de un renglón de PR que no es el elegido (R-22).
const RENGLON: Duration = Duration::from_secs(60);

/// Cuántos renglones se piden a la vez (R-22): con el sondeo de 5 s, 50 renglones caben en 10 tandas, antes del minuto.
const TANDA: usize = 5;

/// Lo que vuelve de los hilos al bucle.
pub enum Llegada {
    /// Toca preguntar otra vez (G3).
    Tic,
    Lista {
        /// La cuenta con la que se pidió (`Datos::vuelta`): lo de una cuenta anterior se descarta.
        vuelta: u64,
        repo: String,
        pestana: Pestana,
        ruta: String,
        resp: Resp,
        /// La llave sigue tomada hasta que se aplica: un clic entre medio no repite el pedido.
        guard: Guard,
    },
    /// Lo de un PR: su detalle o, sin `todo`, lo de su renglón.
    Detalle {
        vuelta: u64,
        repo: String,
        n: u32,
        todo: bool,
        partes: Vec<(Parte, String, Resp)>,
        guard: Guard,
    },
    /// `GET /repos/o/r`: la rama por omisión y los métodos de fusión.
    Repo {
        vuelta: u64,
        repo: String,
        resp: Resp,
        guard: Guard,
    },
    /// La búsqueda de los PR aprobados del repo (R-25).
    Aprobados {
        vuelta: u64,
        repo: String,
        ruta: String,
        resp: Resp,
        guard: Guard,
    },
    /// Si el árbol del checkout está limpio (`None` si `git` no pudo decirlo).
    Arbol {
        repo: String,
        limpio: Option<bool>,
        guard: Guard,
    },
    /// Lo que hizo una acción del PR o issue `n`.
    Hecho {
        vuelta: u64,
        repo: String,
        n: u32,
        hecho: Hecho,
        guard: Guard,
    },
    /// Toca el sondeo de segundo plano (G3).
    TicFondo,
    /// Lo que contestó GitHub a una ruta del fondo.
    Fondo {
        vuelta: u64,
        repo: String,
        ruta: String,
        resp: Resp,
        guard: Guard,
    },
    /// La rama de cada carpeta que se mira, leída otra vez (`None` si ya no es un repo).
    Ramas {
        ramas: Vec<(PathBuf, Option<Rama>)>,
        guard: Guard,
    },
    /// El proyecto de un panel que se abrió: su repo (`None` si no está en GitHub) y la rama de cada carpeta.
    Proyecto {
        root: PathBuf,
        repo: Option<Repo>,
        dirs: Vec<PathBuf>,
        ramas: Vec<(PathBuf, Option<Rama>)>,
    },
}

/// Lo que hizo una acción del detalle, en su hilo.
pub enum Hecho {
    Aprobado(Resp),
    Fusionado(Resp),
    /// Lo que hizo `git` para el botón de ese nombre: la carpeta donde abrir una pestaña, o lo que dijo git.
    Git {
        boton: &'static str,
        fin: Result<Option<PathBuf>, String>,
    },
}

/// Cada pedido del detalle de un PR.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parte {
    Pull,
    Checks,
    Revisiones,
    Archivos,
}

/// Lo que el bucle tiene que hacer por algo que volvió de un hilo.
#[derive(Debug, PartialEq)]
pub enum Pide {
    /// Un 401: el token ya no sirve.
    Desvincular,
    /// La org restringe la app (R-15).
    Aprobacion { org: String, url: String },
    /// Abrir una pestaña en el worktree recién hecho (o que ya estaba).
    Pestana(PathBuf),
}

/// Una respuesta tras la que no se sigue pidiendo lo demás del mismo detalle.
fn corta(resp: &Resp) -> bool {
    matches!(
        resp,
        Resp::Offline | Resp::Unauthorized | Resp::Limited { .. } | Resp::Restricted { .. }
    )
}

/// Lo que se dice de un 4xx que no es el límite ni una org que restringe la app: un 404 o un 422 es un token que no ve
/// el repo `k` (uno fine-grained sin ese repo); otro (un 403 de SAML, por ejemplo), lo que dice GitHub. En `lang`.
pub(super) fn rechazo(k: &str, status: u16, message: &str, lang: &str) -> String {
    match status {
        404 | 422 => t(lang, "no-ve-repo").replace("{repo}", k),
        _ => message.into(),
    }
}

/// Si `n` está en la lista de PR guardada de `g`: un id inventado o de otra lista no actúa.
fn listado(g: &Guardado, n: u32) -> bool {
    g.prs
        .as_ref()
        .is_some_and(|l| l.1.iter().any(|p| p.number == n))
}

/// «o/r»: la llave de un repo.
fn clave(repo: &Repo) -> String {
    format!("{}/{}", repo.owner, repo.name)
}

fn ruta_pull(k: &str, n: u32) -> String {
    format!("/repos/{k}/pulls/{n}")
}

pub(super) fn ruta_checks(k: &str, sha: &str) -> String {
    format!("/repos/{k}/commits/{sha}/check-runs?per_page=50")
}

/// El commit de la cabeza que ya se sabe de `p`, para pedir sus checks aunque `GET /pulls/{n}` conteste 304.
fn cabeza(p: &github::Pr) -> Option<String> {
    p.detalle
        .as_ref()
        .map(|d| d.sha.clone())
        .filter(|s| !s.is_empty())
}

/// Un proyecto de la app: su raíz, su repo (`None` si no está en GitHub) y sus carpetas.
type Proyecto = (PathBuf, Option<Repo>, Vec<PathBuf>);

/// La capa de GitHub: si está abierta, en qué pestaña y filtro, el repo del foco, lo guardado de cada repo y lo que
/// está en curso.
pub struct Datos {
    pub abierta: bool,
    pestana: Pestana,
    filtros: (Filtro, Filtro),
    elegidos: (Option<u32>, Option<u32>),
    /// `None` mientras no se sabe; `Some(None)` si el foco no está en GitHub.
    repo: Option<Option<Repo>>,
    guardados: HashMap<String, Guardado>,
    /// Las listas (repo y pestaña) cuyo último pedido no tuvo respuesta.
    fallos: HashSet<(String, Pestana)>,
    /// Las listas (repo y pestaña) que GitHub rechazó con un 4xx, con lo que dice la capa: no se vuelven a pedir hasta
    /// «Reintentar» o hasta que cambie la cuenta.
    rechazos: HashMap<(String, Pestana), String>,
    /// Hasta cuándo no hay cuota de lo demás (`Cuota::Core`): mientras, no se pide nada.
    limite: Option<SystemTime>,
    /// Hasta cuándo no hay cuota de búsquedas: mientras, no se pide ninguna, y lo demás sigue.
    limite_busqueda: Option<SystemTime>,
    /// Los repos («o/r») cuya org no aprobó la app, con la org.
    restringidos: HashMap<String, String>,
    encurso: Encurso,
    /// La última hoja que se mandó: una igual no se vuelve a mandar.
    enviada: Option<Sheet>,
    /// Cambia con la cuenta: lo que vuelva de una cuenta anterior se descarta.
    vuelta: u64,
    /// El hilo del sondeo sigue mientras valga `true`.
    sondeo: Option<Arc<AtomicBool>>,
    api: String,
    cada: Duration,
    avisar: Arc<dyn Fn(Llegada) + Send + Sync>,
    /// El idioma de la capa, el del `hello` (`idioma::del_hello`); español hasta que llega.
    pub lang: &'static str,
    /// La carpeta del panel con foco cuyo repo es `repo` (`poner_foco`).
    foco: Option<PathBuf>,
    /// La rama de cada carpeta que mira el fondo: la del foco y las del proyecto abierto.
    ramas: HashMap<PathBuf, Rama>,
    /// El último panel del proyecto que se abrió: su raíz, su repo (`None` si no está en GitHub) y sus carpetas. Y la
    /// raíz que se pidió leer: lo que vuelva de otra se descarta.
    proyecto: Option<Proyecto>,
    proyecto_pedido: Option<PathBuf>,
    /// El último proyecto que se abrió de cada repo («o/r»): «Reintentar» vuelve al de su panel.
    proyectos: HashMap<String, Proyecto>,
    /// Lo último que se mandó al pie de cada panel y del panel del proyecto: lo igual no se repite.
    pies: HashMap<String, Vec<Field>>,
    panel_enviado: Vec<FromPlugin>,
    /// El hilo del sondeo de segundo plano ya corre.
    fondo_corre: bool,
    /// El proyecto cuyo panel está fijado, y hasta cuándo vale (R-36).
    fijado: Option<(PathBuf, Instant)>,
    /// Cuándo se leyeron las ramas por última vez.
    ramas_en: Option<Instant>,
}

impl Datos {
    /// `api` es la URL de la API; `cada`, el plazo del sondeo; `avisar` lleva al bucle lo que vuelve de los hilos.
    pub fn new(
        api: String,
        cada: Duration,
        avisar: impl Fn(Llegada) + Send + Sync + 'static,
    ) -> Datos {
        Datos {
            abierta: false,
            pestana: Pestana::Prs,
            filtros: (Filtro::Revision, Filtro::Asignados),
            elegidos: (None, None),
            repo: None,
            guardados: HashMap::new(),
            fallos: HashSet::new(),
            rechazos: HashMap::new(),
            limite: None,
            limite_busqueda: None,
            restringidos: HashMap::new(),
            encurso: Encurso::default(),
            enviada: None,
            vuelta: 0,
            sondeo: None,
            api,
            cada,
            avisar: Arc::new(avisar),
            lang: "es",
            foco: None,
            ramas: HashMap::new(),
            proyecto: None,
            proyecto_pedido: None,
            proyectos: HashMap::new(),
            pies: HashMap::new(),
            panel_enviado: Vec::new(),
            fondo_corre: false,
            fijado: None,
            ramas_en: None,
        }
    }

    /// Abre la capa en `pestana` y arranca el sondeo (G3): un `Tic` cada `cada` mientras siga abierta.
    pub fn abrir(&mut self, pestana: Pestana) {
        self.abierta = true;
        self.pestana = pestana;
        self.enviada = None;
        if self.sondeo.is_none() {
            let sigue = Arc::new(AtomicBool::new(true));
            self.sondeo = Some(sigue.clone());
            let (cada, avisar) = (self.cada, self.avisar.clone());
            thread::spawn(move || {
                loop {
                    thread::sleep(cada);
                    if !sigue.load(Ordering::Relaxed) {
                        return;
                    }
                    avisar(Llegada::Tic);
                }
            });
        }
    }

    /// La capa se cerró (Esc, un clic fuera u otra capa): el sondeo para.
    pub fn cerrar(&mut self) {
        self.abierta = false;
        self.enviada = None;
        if let Some(sigue) = self.sondeo.take() {
            sigue.store(false, Ordering::Relaxed);
        }
    }

    /// La cuenta cambió (se vinculó o se desvinculó): lo guardado, los límites y las restricciones eran de la
    /// anterior, y lo que todavía esté en camino también.
    pub fn olvidar(&mut self) {
        self.guardados.clear();
        self.fallos.clear();
        self.rechazos.clear();
        self.limite = None;
        self.limite_busqueda = None;
        self.restringidos.clear();
        self.vuelta += 1;
    }

    /// El repo del panel con foco, ya leído; `None` si no está en GitHub. `true` si es otro. Lo elegido es un número
    /// del repo de antes: en otro sería otro PR, y se suelta.
    pub fn poner_repo(&mut self, repo: Option<Repo>) -> bool {
        let otro = self.repo.as_ref() != Some(&repo);
        if self
            .repo
            .iter()
            .flatten()
            .map(clave)
            .ne(repo.iter().map(clave))
        {
            self.elegidos = (None, None);
        }
        self.repo = Some(repo);
        otro
    }

    fn filtro(&self) -> Filtro {
        match self.pestana {
            Pestana::Prs => self.filtros.0,
            Pestana::Issues => self.filtros.1,
        }
    }

    fn elegido(&self) -> Option<u32> {
        match self.pestana {
            Pestana::Prs => self.elegidos.0,
            Pestana::Issues => self.elegidos.1,
        }
    }

    /// El PR elegido de la lista guardada del repo `k`: el que se eligió si sigue en ella; si no, el primero.
    fn elegido_pr(&self, k: &str) -> Option<u32> {
        let (_, prs, _) = self.guardados.get(k)?.prs.as_ref()?;
        elegido_de(prs.iter().map(|p| p.number), self.elegidos.0)
    }

    /// El repo al que se le puede pedir: con la capa abierta, sesión, sin límite y sin restricción de su org.
    fn a_pedir<'a>(
        &mut self,
        cred: Option<(&'a Secret, &'a str)>,
    ) -> Option<(Repo, &'a Secret, &'a str)> {
        let (token, login) = cred?;
        let repo = self.repo.clone().flatten().filter(|_| self.abierta)?;
        if self.restringidos.contains_key(&clave(&repo)) || self.sin_cuota(Cuota::Core) {
            return None;
        }
        Some((repo, token, login))
    }

    /// Si `cuota` está agotada ahora. Un límite que ya venció se suelta.
    fn sin_cuota(&mut self, cuota: Cuota) -> bool {
        let limite = match cuota {
            Cuota::Core => &mut self.limite,
            Cuota::Search => &mut self.limite_busqueda,
        };
        match *limite {
            Some(hasta) if SystemTime::now() < hasta => true,
            Some(_) => {
                *limite = None;
                false
            }
            None => false,
        }
    }

    /// Guarda el límite de `cuota` hasta `until`.
    fn poner_limite(&mut self, until: SystemTime, cuota: Cuota) {
        match cuota {
            Cuota::Core => self.limite = Some(until),
            Cuota::Search => self.limite_busqueda = Some(until),
        }
    }

    /// Pide la lista de la pestaña y el detalle del PR elegido: con `siempre` (el sondeo, «Reintentar»), todo; si
    /// no, solo lo que falta. Un pedido en curso no se repite.
    pub fn pedir(&mut self, cred: Option<(&Secret, &str)>, siempre: bool) {
        self.pedir_arbol();
        let Some((repo, token, login)) = self.a_pedir(cred) else {
            return;
        };
        let k = clave(&repo);
        if self.rechazos.contains_key(&(k.clone(), self.pestana)) {
            return;
        }
        let ruta = self.filtro().ruta(&repo, login);
        // Sin cuota de búsquedas, la lista de un filtro que busca espera; lo demás sigue.
        let con_cuota = !self.sin_cuota(Cuota::de_ruta(&ruta));
        let g = self.guardados.entry(k.clone()).or_default();
        let tiene = g.leido(self.pestana).is_some();
        if (siempre || !tiene) && con_cuota {
            // Sin lo guardado, un 304 no serviría: va sin `ETag`.
            let etag = g.etags.get(&ruta).filter(|_| tiene).cloned();
            self.pedir_lista(token, k, ruta, etag);
        }
        if tiene {
            self.pedir_info(cred);
        }
        self.pedir_detalle(cred, siempre);
    }

    /// `GET /repos/o/r` del repo con foco, si falta: la base de «Empezar» y los métodos del menú de fusionar. Se pide
    /// una vez por sesión del plugin; si el repo cambia de métodos a media sesión, GitHub lo dice al fusionar.
    fn pedir_info(&mut self, cred: Option<(&Secret, &str)>) {
        let Some((repo, token, _)) = self.a_pedir(cred) else {
            return;
        };
        let k = clave(&repo);
        if self.guardados.get(&k).is_some_and(|g| g.info.is_some()) {
            return;
        }
        let ruta = format!("/repos/{k}");
        let Some(guard) = self.encurso.tomar(&ruta) else {
            return;
        };
        let api = Api::new(self.api.clone(), Some(token.clone()));
        let (avisar, vuelta) = (self.avisar.clone(), self.vuelta);
        thread::spawn(move || {
            let resp = api.get(&ruta, None);
            avisar(Llegada::Repo {
                vuelta,
                repo: k,
                resp,
                guard,
            });
        });
    }

    /// Con los issues a la vista, si el árbol del checkout está limpio, para «Empezar aquí» (`git status`, en un hilo).
    fn pedir_arbol(&self) {
        let Some(Some(repo)) = self.repo.clone().filter(|_| self.abierta) else {
            return;
        };
        if self.pestana != Pestana::Issues {
            return;
        }
        let k = clave(&repo);
        let Some(guard) = self.encurso.tomar(&format!("arbol:{k}")) else {
            return;
        };
        let (avisar, lang) = (self.avisar.clone(), self.lang);
        thread::spawn(move || {
            let limpio = acciones::arbol_limpio(&repo.root, lang).ok();
            avisar(Llegada::Arbol {
                repo: k,
                limpio,
                guard,
            });
        });
    }

    fn pedir_lista(&self, token: &Secret, repo: String, ruta: String, etag: Option<String>) {
        let Some(guard) = self.encurso.tomar(&ruta) else {
            return;
        };
        let api = Api::new(self.api.clone(), Some(token.clone()));
        let (avisar, pestana, vuelta) = (self.avisar.clone(), self.pestana, self.vuelta);
        thread::spawn(move || {
            let resp = api.get(&ruta, etag.as_deref());
            avisar(Llegada::Lista {
                vuelta,
                repo,
                pestana,
                ruta,
                resp,
                guard,
            });
        });
    }

    /// El detalle del PR elegido: `GET /pulls/{n}` (la rama y su commit, que la búsqueda no trae), sus checks, sus
    /// revisiones y sus archivos, en un hilo y en ese orden.
    fn pedir_detalle(&mut self, cred: Option<(&Secret, &str)>, siempre: bool) {
        if self.pestana != Pestana::Prs {
            return;
        }
        let Some((repo, token, _)) = self.a_pedir(cred) else {
            return;
        };
        let k = clave(&repo);
        let elegido = self.elegidos.0;
        let Some(g) = self.guardados.get_mut(&k) else {
            return;
        };
        let Some((_, prs, _)) = &mut g.prs else {
            return;
        };
        let elegido = elegido_de(prs.iter().map(|p| p.number), elegido);
        let Some(p) = prs.iter_mut().find(|p| Some(p.number) == elegido) else {
            return;
        };
        // Lo de su renglón no basta: el detalle trae también sus revisiones.
        let revisado = p.detalle.as_ref().is_some_and(|d| d.revisado);
        if revisado && !siempre {
            return;
        }
        let Some(guard) = self.encurso.tomar(&format!("{k}#{}", p.number)) else {
            return;
        };
        p.pedido = Some(Instant::now());
        // Los `ETag` solo con el detalle guardado: un 304 sin él lo dejaría vacío.
        let etags = if revisado {
            g.etags.clone()
        } else {
            HashMap::new()
        };
        let (n, sha) = (p.number, cabeza(p));
        self.pedir_pr(token, k, n, sha, etags, true, guard);
    }

    /// Lo de cada renglón de la lista de PR a la vista (R-22): su +/− y su CI, con `GET /pulls/{n}` y los checks de su
    /// cabeza, una vez cada `RENGLON` por PR y de a `TANDA` a la vez, para no pedir 50 de golpe. Va cuando vuelve la
    /// lista (con el sondeo, cada 5 s), así que 50 renglones se reparten en 10 tandas, antes del minuto. El elegido no
    /// entra: su detalle va con el sondeo.
    fn pedir_renglones(&mut self, cred: Option<(&Secret, &str)>) {
        if self.pestana != Pestana::Prs {
            return;
        }
        let Some((repo, token, _)) = self.a_pedir(cred) else {
            return;
        };
        let k = clave(&repo);
        let elegido = self.elegidos.0;
        let Some(g) = self.guardados.get_mut(&k) else {
            return;
        };
        let Some((_, prs, _)) = &mut g.prs else {
            return;
        };
        let elegido = elegido_de(prs.iter().map(|p| p.number), elegido);
        let ahora = Instant::now();
        let mut tanda = Vec::new();
        for p in prs.iter_mut() {
            if tanda.len() == TANDA {
                break;
            }
            let toca = p.pedido.is_none_or(|t| ahora.duration_since(t) >= RENGLON);
            if Some(p.number) == elegido || !toca {
                continue;
            }
            let Some(guard) = self.encurso.tomar(&format!("{k}#{}", p.number)) else {
                continue;
            };
            p.pedido = Some(ahora);
            let sha = cabeza(p);
            // Con lo de su renglón guardado van sus `ETag`: un 304 no gasta cuota.
            let mut etags = HashMap::new();
            if p.detalle.is_some() {
                let rutas = [ruta_pull(&k, p.number)]
                    .into_iter()
                    .chain(sha.as_deref().map(|s| ruta_checks(&k, s)));
                for ruta in rutas {
                    if let Some(etag) = g.etags.get(&ruta) {
                        etags.insert(ruta, etag.clone());
                    }
                }
            }
            tanda.push((p.number, sha, etags, guard));
        }
        for (n, sha, etags, guard) in tanda {
            self.pedir_pr(token, k.clone(), n, sha, etags, false, guard);
        }
    }

    /// «aprobado» en los renglones (R-25): una búsqueda de los PR abiertos con revisión aprobada, a lo más una vez cada
    /// `RENGLON`, con su `ETag` si ya se leyó. Va cuando vuelve la lista de PR a la vista.
    fn pedir_aprobados(&mut self, cred: Option<(&Secret, &str)>) {
        if self.pestana != Pestana::Prs {
            return;
        }
        let Some((repo, token, _)) = self.a_pedir(cred) else {
            return;
        };
        if self.sin_cuota(Cuota::Search) {
            return;
        }
        let k = clave(&repo);
        let ruta = format!("/search/issues?q=is:pr+is:open+review:approved+repo:{k}&per_page=50");
        let g = self.guardados.entry(k.clone()).or_default();
        let ahora = Instant::now();
        if g.aprobados_pedido
            .is_some_and(|t| ahora.duration_since(t) < RENGLON)
        {
            return;
        }
        let Some(guard) = self.encurso.tomar(&ruta) else {
            return;
        };
        g.aprobados_pedido = Some(ahora);
        // Sin la búsqueda guardada, un 304 no serviría: va sin `ETag`.
        let etag = g
            .etags
            .get(&ruta)
            .filter(|_| g.aprobados.is_some())
            .cloned();
        let api = Api::new(self.api.clone(), Some(token.clone()));
        let (avisar, vuelta) = (self.avisar.clone(), self.vuelta);
        thread::spawn(move || {
            let resp = api.get(&ruta, etag.as_deref());
            avisar(Llegada::Aprobados {
                vuelta,
                repo: k,
                ruta,
                resp,
                guard,
            });
        });
    }

    /// Pide lo del PR `n` en un hilo: `GET /pulls/{n}` y los checks de su cabeza (`sha` si el PR no la trae) y, con
    /// `todo`, también sus revisiones y sus archivos. Lo que vuelve es un `Detalle`; `guard` es la llave del PR, la
    /// misma para su renglón y su detalle.
    #[expect(
        clippy::too_many_arguments,
        reason = "lo de un pedido, sin un tipo que solo sirva para llamarlo"
    )]
    fn pedir_pr(
        &self,
        token: &Secret,
        k: String,
        n: u32,
        sha: Option<String>,
        etags: HashMap<String, String>,
        todo: bool,
        guard: Guard,
    ) {
        let api = Api::new(self.api.clone(), Some(token.clone()));
        let (avisar, vuelta) = (self.avisar.clone(), self.vuelta);
        thread::spawn(move || {
            let get = |ruta: &str| api.get(ruta, etags.get(ruta).map(String::as_str));
            let pull = ruta_pull(&k, n);
            let resp = get(&pull);
            let sha = match &resp {
                Resp::Fresh { body, .. } => Some(de(body, "head", "sha")).filter(|s| !s.is_empty()),
                _ => sha,
            };
            let mut sigue = !corta(&resp);
            let mut partes = vec![(Parte::Pull, pull, resp)];
            let mut resto = Vec::new();
            if let Some(sha) = sha {
                resto.push((Parte::Checks, ruta_checks(&k, &sha)));
            }
            if todo {
                resto.push((
                    Parte::Revisiones,
                    format!("/repos/{k}/pulls/{n}/reviews?per_page=50"),
                ));
                resto.push((
                    Parte::Archivos,
                    format!("/repos/{k}/pulls/{n}/files?per_page=50"),
                ));
            }
            for (parte, ruta) in resto {
                if !sigue {
                    break;
                }
                let resp = get(&ruta);
                sigue = !corta(&resp);
                partes.push((parte, ruta, resp));
            }
            avisar(Llegada::Detalle {
                vuelta,
                repo: k,
                n,
                todo,
                partes,
                guard,
            });
        });
    }

    /// Un clic en la capa, o en «Reintentar» de la sección del panel del proyecto, que llega igual.
    pub fn clic(&mut self, button: &str, cred: Option<(&Secret, &str)>) -> Vec<FromPlugin> {
        if let Some(p) = Pestana::del_boton(button) {
            self.pestana = p;
            self.pedir(cred, false);
        } else if let Some(f) = Filtro::PRS
            .iter()
            .chain(&Filtro::ISSUES)
            .find(|f| f.boton() == button)
        {
            self.pestana = f.pestana();
            if self.filtro() != *f {
                match self.pestana {
                    Pestana::Prs => self.filtros.0 = *f,
                    Pestana::Issues => self.filtros.1 = *f,
                }
                // Lo guardado de la pestaña era de otro filtro.
                if let Some(Some(repo)) = &self.repo
                    && let Some(g) = self.guardados.get_mut(&clave(repo))
                {
                    match self.pestana {
                        Pestana::Prs => g.soltar_prs(),
                        Pestana::Issues => g.issues = None,
                    }
                    self.fallos.remove(&(clave(repo), self.pestana));
                    self.rechazos.remove(&(clave(repo), self.pestana));
                }
            }
            self.pedir(cred, false);
        } else if button == REINTENTAR {
            if let Some(Some(repo)) = &self.repo {
                let k = clave(repo);
                self.fallos.remove(&(k.clone(), self.pestana));
                self.rechazos.remove(&(k.clone(), self.pestana));
                // Una org que no aprobaba la app pudo aprobarla: se vuelve a preguntar.
                self.restringidos.remove(&k);
                // Lo que el fondo dejó de pedir por un rechazo también se vuelve a intentar.
                if let Some(g) = self.guardados.get_mut(&k) {
                    g.fondo
                        .fallos
                        .retain(|_, f| !matches!(f, Fallo::Rechazo(_)));
                }
            }
            self.pedir(cred, true);
        } else if let Some(k) = button.strip_prefix(REINTENTAR_SECCION) {
            self.reintentar_seccion(k, cred);
        } else if let Some((que, resto)) = button.split_once(':')
            && let Ok(n) = resto.split(':').next().unwrap_or("").parse::<u32>()
        {
            // Lo que va tras el número: la cabeza que se vio en `aprobar:318:<sha>`, y la cabeza y la base que mostró el
            // menú en `ahora:318:<sha>:<base>`.
            let extra = resto.split_once(':').map_or("", |(_, e)| e);
            match que {
                "pr" => {
                    self.elegidos.0 = Some(n);
                    self.pedir(cred, false);
                }
                "issue" => self.elegidos.1 = Some(n),
                "github" => {
                    if let Some(Some(r)) = &self.repo {
                        let url = format!(
                            "{}/{}/{}/issues/{n}",
                            crate::sesion::GITHUB,
                            r.owner,
                            r.name
                        );
                        return vec![FromPlugin::OpenUrl { url }];
                    }
                }
                que => self.accion(que, n, extra, cred),
            }
        }
        Vec::new()
    }

    /// Una acción del detalle del PR o issue `n`. Escribir en GitHub o crear algo solo pasa con su clic, y fusionar,
    /// en dos pasos: el clic en «Fusionar» abre el menú (la app) y la fusión sale con «Fusionar ahora en <base>».
    /// `extra` es lo que trae el id tras el número (la cabeza en `ahora`). Solo se actúa sobre un PR o issue que está en
    /// la lista guardada del repo con foco y con su botón prendido.
    fn accion(&mut self, que: &str, n: u32, extra: &str, cred: Option<(&Secret, &str)>) {
        let Some(Some(repo)) = self.repo.clone() else {
            return;
        };
        let lang = self.lang;
        let k = clave(&repo);
        let g = self.guardados.entry(k.clone()).or_default();
        if let Some(metodo) = Metodo::del_boton(que) {
            let e = g.fusiones.entry(n).or_default();
            e.metodo = Some(metodo);
            e.error = None;
            return;
        }
        match que {
            "borrar" => {
                let Some(p) = g
                    .prs
                    .as_ref()
                    .and_then(|l| l.1.iter().find(|p| p.number == n))
                else {
                    return;
                };
                let head = p.head.clone();
                let e = g.fusiones.entry(n).or_default();
                e.borrar = Some(!e.borra(&head));
            }
            "ahora" => self.fusionar(&k, n, extra, cred),
            "aprobar" => {
                // Sin la cabeza que se vio no se aprueba: la aprobación es de ese commit. Tampoco tu propio PR.
                let tuyo = g
                    .prs
                    .as_ref()
                    .and_then(|l| l.1.iter().find(|p| p.number == n))
                    .is_some_and(|p| cred.is_some_and(|(_, login)| p.author == login));
                if extra.is_empty() || tuyo || !listado(g, n) || self.apagado(&k).is_some() {
                    return;
                }
                let Some((_, token, _)) = self.a_pedir(cred) else {
                    return;
                };
                let api = Api::new(self.api.clone(), Some(token.clone()));
                let (r, sha) = (k.clone(), extra.to_string());
                self.hacer(&k, n, move || {
                    Hecho::Aprobado(acciones::aprobar(&api, &r, n, &sha))
                });
            }
            "aqui" | "worktree" => {
                let issue = g
                    .issues
                    .as_ref()
                    .and_then(|l| l.1.iter().find(|i| i.number == n));
                let (Some(issue), Some(base)) = (issue, rama_base(g)) else {
                    return;
                };
                let rama = acciones::rama_del_issue(n, &issue.title);
                let root = repo.root.clone();
                if que == "aqui" {
                    self.hacer(&k, n, move || Hecho::Git {
                        boton: t(lang, "empezar-aqui"),
                        fin: acciones::empezar_aqui(&root, &rama, &base, lang).map(|()| None),
                    });
                } else {
                    let ruta = acciones::ruta_worktree(&root, &repo.name, n);
                    self.hacer(&k, n, move || Hecho::Git {
                        boton: t(lang, "empezar-worktree"),
                        fin: acciones::empezar_en_worktree(&root, &rama, &base, &ruta, lang)
                            .map(|()| Some(ruta)),
                    });
                }
            }
            "revisar" => {
                if !listado(g, n) {
                    return;
                }
                let root = repo.root.clone();
                let ruta = acciones::ruta_worktree(&root, &repo.name, n);
                self.hacer(&k, n, move || Hecho::Git {
                    boton: t(lang, "revisar-worktree"),
                    fin: acciones::revisar_en_worktree(&root, n, &ruta, lang).map(|()| Some(ruta)),
                });
            }
            // «Fusionar» solo abre su menú: nada va a GitHub.
            _ => {}
        }
    }

    /// «Fusionar ahora en <base>»: con el método elegido, la cabeza que mostró el menú (si ya no es la de GitHub, o el
    /// número es de otro repo, GitHub contesta 409 y no fusiona) y, si se marcó, el borrado de la rama (solo si es de
    /// este repo). `vista` es `<sha>:<base>`, lo que mostró el menú: si la base ya no es la del PR, no se manda nada.
    /// Si «Fusionar» se apagó con el menú abierto, o la base cambió, lo dice el renglón del aviso y nada va a GitHub.
    fn fusionar(&mut self, k: &str, n: u32, vista: &str, cred: Option<(&Secret, &str)>) {
        let (sha, base) = vista.split_once(':').unwrap_or((vista, ""));
        if sha.is_empty() || base.is_empty() {
            return;
        }
        let Some((_, token, _)) = self.a_pedir(cred) else {
            return;
        };
        let (apagado, lang) = (self.apagado(k), self.lang);
        let Some(g) = self.guardados.get_mut(k) else {
            return;
        };
        let p = g
            .prs
            .as_ref()
            .and_then(|l| l.1.iter().find(|p| p.number == n));
        let (Some(p), Some(info)) = (p, &g.info) else {
            return;
        };
        // Sin sus revisiones no se sabe si faltan: el menú no se ofreció.
        let Some(d) = p.detalle.as_ref().filter(|d| d.revisado) else {
            return;
        };
        if let Some(no) = apagado.or_else(|| acciones::por_que_no(p, lang)) {
            g.avisos.insert(n, (t(lang, "fusionar"), no));
            return;
        }
        if p.base != base {
            let dice = t(lang, "otra-base")
                .replace("{base}", base)
                .replace("{otra}", &p.base);
            g.avisos.insert(n, (t(lang, "fusionar"), dice));
            return;
        }
        let e = g.fusiones.get(&n).cloned().unwrap_or_default();
        let Some(metodo) = acciones::metodo_elegido(info, &e) else {
            return;
        };
        let borrar = (e.borra(&p.head) && d.propia && !p.head.is_empty()).then(|| p.head.clone());
        let (api, r, sha) = (
            Api::new(self.api.clone(), Some(token.clone())),
            k.to_string(),
            sha.to_string(),
        );
        self.hacer(k, n, move || {
            let resp = acciones::fusionar(&api, &r, n, metodo, &sha, borrar.as_deref(), lang);
            Hecho::Fusionado(resp)
        });
    }

    /// Por qué «Aprobar» y «Fusionar» están apagados en el repo `k` ahora (sin red, el límite), como en la capa.
    fn apagado(&self, k: &str) -> Option<String> {
        let vacio = Guardado::default();
        let g = self.guardados.get(k).unwrap_or(&vacio);
        capa::apagado(&self.estado(k, g, true, SystemTime::now()), self.lang)
    }

    /// Corre `trabajo` en un hilo, uno a la vez por PR o issue, y lleva lo que hizo al bucle.
    fn hacer(&self, k: &str, n: u32, trabajo: impl FnOnce() -> Hecho + Send + 'static) {
        let Some(guard) = self.encurso.tomar(&format!("accion:{k}#{n}")) else {
            return;
        };
        let (avisar, vuelta, repo) = (self.avisar.clone(), self.vuelta, k.to_string());
        thread::spawn(move || {
            let hecho = trabajo();
            avisar(Llegada::Hecho {
                vuelta,
                repo,
                n,
                hecho,
                guard,
            });
        });
    }

    /// Lo que volvió de una acción. El PR aprobado o fusionado se pone al día sin esperar el sondeo.
    fn hecho(
        &mut self,
        k: &str,
        n: u32,
        hecho: Hecho,
        vigente: bool,
        cred: Option<(&Secret, &str)>,
    ) -> Option<Pide> {
        match hecho {
            // Lo que GitHub le contestó a la cuenta anterior ya no vale.
            Hecho::Aprobado(_) | Hecho::Fusionado(_) if !vigente => None,
            Hecho::Aprobado(resp) => match self.de_accion(k, resp) {
                Ok(_) => {
                    let g = self.guardados.entry(k.into()).or_default();
                    g.avisos.remove(&n);
                    // Su renglón dice «aprobado» ya, sin esperar la búsqueda del siguiente minuto.
                    if let Some(aprobados) = &mut g.aprobados {
                        aprobados.insert(n);
                    }
                    self.pedir_detalle(cred, true);
                    None
                }
                Err((que, pide)) => {
                    if let Some(que) = que {
                        let g = self.guardados.entry(k.into()).or_default();
                        g.avisos.insert(n, (t(self.lang, "aprobar"), que));
                    }
                    pide
                }
            },
            Hecho::Fusionado(resp) => {
                let fin = self.de_accion(k, resp).and_then(|body| {
                    if body.get("merged") == Some(&Value::Bool(true)) {
                        Ok(())
                    } else {
                        let dice = github::texto(&body, "message");
                        Err((Some(dice).filter(|m| !m.is_empty()), None))
                    }
                });
                let lang = self.lang;
                let g = self.guardados.entry(k.into()).or_default();
                match fin {
                    Ok(()) => {
                        g.fusiones.remove(&n);
                        g.avisos.remove(&n);
                        self.pedir(cred, true);
                        None
                    }
                    Err((que, pide)) => {
                        // En el menú y en el renglón del aviso: se ve aunque la app cierre el menú.
                        let que = que.unwrap_or_else(|| t(lang, "no-fusiono").into());
                        g.fusiones.entry(n).or_default().error = Some(que.clone());
                        g.avisos.insert(n, (t(lang, "fusionar"), que));
                        // Un 409 es que la cabeza cambió: el detalle trae la nueva y el menú, su `sha`.
                        self.pedir_detalle(cred, true);
                        pide
                    }
                }
            }
            Hecho::Git { boton, fin } => {
                let g = self.guardados.entry(k.into()).or_default();
                match fin {
                    Ok(abrir) => {
                        g.avisos.remove(&n);
                        // «Empezar aquí» cambió de rama: el árbol se vuelve a mirar.
                        self.pedir_arbol();
                        abrir.map(Pide::Pestana)
                    }
                    Err(que) => {
                        g.avisos.insert(n, (boton, que));
                        None
                    }
                }
            }
        }
    }

    /// Lo que contestó GitHub a una acción: su cuerpo, o lo que se dice en una línea (en el idioma del `hello`; lo que
    /// dice GitHub, como llega) y lo que el bucle tiene que hacer. Un 401 o una org que restringe la app cambian la capa
    /// entera: no llevan línea.
    fn de_accion(&mut self, k: &str, resp: Resp) -> Result<Value, (Option<String>, Option<Pide>)> {
        match resp {
            Resp::Fresh { body, .. } => Ok(body),
            Resp::Same => Ok(Value::Null),
            // Un 2xx que no es JSON: GitHub no contestó, como al vincular (R-17).
            Resp::Rejected {
                status: 200..=299, ..
            }
            | Resp::Offline => Err((Some(t(self.lang, "no-contesto").into()), None)),
            Resp::Rejected { message, .. } => Err((Some(message), None)),
            Resp::Limited { until, cuota } => {
                self.poner_limite(until, cuota);
                Err((Some(t(self.lang, "limite").into()), None))
            }
            otra => Err((None, self.fatal(k, Pestana::Prs, otra))),
        }
    }

    /// Lo que volvió de un hilo. `cred` es la sesión de ahora: lo de una ruta que ya no es la del filtro se descarta.
    pub fn aplicar(&mut self, llegada: Llegada, cred: Option<(&Secret, &str)>) -> Option<Pide> {
        match llegada {
            Llegada::Tic => {
                self.pedir(cred, true);
                None
            }
            Llegada::Lista { vuelta, guard, .. }
            | Llegada::Detalle { vuelta, guard, .. }
            | Llegada::Repo { vuelta, guard, .. }
            | Llegada::Aprobados { vuelta, guard, .. }
            | Llegada::Fondo { vuelta, guard, .. }
                if vuelta != self.vuelta =>
            {
                drop(guard);
                // Era de la cuenta anterior: la nueva pide lo suyo ya, sin esperar al sondeo.
                self.pedir(cred, false);
                self.pedir_fondo(cred);
                None
            }
            Llegada::Lista {
                repo,
                pestana,
                ruta,
                resp,
                guard,
                ..
            } => {
                let hay_datos = matches!(resp, Resp::Fresh { .. } | Resp::Same);
                let pide = self.lista(&repo, pestana, &ruta, resp, cred.map(|c| c.1));
                drop(guard);
                if hay_datos {
                    // Ya está la lista: el repo y el detalle del PR elegido, si faltan, y los renglones que toquen.
                    self.pedir_info(cred);
                    self.pedir_detalle(cred, false);
                    self.pedir_renglones(cred);
                    self.pedir_aprobados(cred);
                }
                pide
            }
            Llegada::Detalle {
                repo,
                n,
                todo,
                partes,
                guard,
                ..
            } => {
                let mut pide = None;
                for (parte, ruta, resp) in partes {
                    pide = self.detalle(&repo, n, parte, ruta, resp).or(pide);
                }
                drop(guard);
                if !todo && self.pestana == Pestana::Prs && self.elegido_pr(&repo) == Some(n) {
                    // Se eligió este PR mientras volvía lo de su renglón: su detalle no pudo salir, y sale ahora.
                    self.pedir_detalle(cred, false);
                }
                pide
            }
            Llegada::Repo {
                repo, resp, guard, ..
            } => {
                drop(guard);
                match resp {
                    Resp::Fresh { body, .. } => {
                        self.guardados.entry(repo).or_default().info = Some(body);
                        None
                    }
                    // Se vuelve a pedir con la lista.
                    Resp::Same | Resp::Offline | Resp::Rejected { .. } => None,
                    otra => self.fatal(&repo, self.pestana, otra),
                }
            }
            Llegada::Aprobados {
                repo,
                ruta,
                resp,
                guard,
                ..
            } => {
                drop(guard);
                match resp {
                    Resp::Fresh { body, etag, .. } => {
                        let g = self.guardados.entry(repo).or_default();
                        g.aprobados = Some(prs(&body).iter().map(|p| p.number).collect());
                        if let Some(etag) = etag {
                            g.etags.insert(ruta, etag);
                        }
                        None
                    }
                    // Se queda lo que se sabía; se vuelve a pedir en el siguiente minuto.
                    Resp::Same | Resp::Offline => None,
                    Resp::Rejected { status, message } => {
                        eprintln!("github: GitHub no dio los PR aprobados ({status}): {message}");
                        None
                    }
                    otra => self.fatal(&repo, Pestana::Prs, otra),
                }
            }
            Llegada::Arbol {
                repo,
                limpio,
                guard,
            } => {
                drop(guard);
                self.guardados.entry(repo).or_default().limpio = limpio;
                None
            }
            Llegada::Hecho {
                vuelta,
                repo,
                n,
                hecho,
                guard,
            } => {
                drop(guard);
                let vigente = vuelta == self.vuelta;
                self.hecho(&repo, n, hecho, vigente, cred)
            }
            Llegada::TicFondo => {
                self.leer_ramas();
                self.pedir_fondo(cred);
                None
            }
            Llegada::Fondo {
                repo,
                ruta,
                resp,
                guard,
                ..
            } => {
                drop(guard);
                // Un check que no está (un commit que GitHub no tiene, un 422) se sigue pidiendo: puede llegar.
                let lista = !ruta.contains("/check-runs");
                let g = self.guardados.entry(repo.clone()).or_default();
                match resp {
                    Resp::Fresh { body, etag, total } => {
                        g.fondo.contesto(&ruta);
                        g.fondo.leidas.insert(ruta, Respuesta { etag, body, total });
                        // Con los PR abiertos o una rama nueva, puede faltar la CI de alguna cabeza.
                        self.pedir_fondo(cred);
                        None
                    }
                    Resp::Same => {
                        g.fondo.contesto(&ruta);
                        None
                    }
                    // Se queda lo que se sabía, la sección dice qué pasa y se vuelve a pedir a su ritmo. Los `fallos` de
                    // la capa no cambian: su estado es de sus pedidos.
                    Resp::Offline => {
                        g.fondo.fallos.insert(ruta, Fallo::SinRed);
                        None
                    }
                    Resp::Rejected { status, message } => {
                        if lista {
                            eprintln!(
                                "github: GitHub rechazó una lista del fondo ({status}): {message}"
                            );
                        }
                        let fallo = if lista && (400..500).contains(&status) {
                            Fallo::Rechazo(rechazo(&repo, status, &message, self.lang))
                        } else {
                            Fallo::NoContesto
                        };
                        g.fondo.fallos.insert(ruta, fallo);
                        None
                    }
                    Resp::Limited { until, cuota } => {
                        self.poner_limite(until, cuota);
                        // No pide nada de esa cuota: deja dicho el límite en sus rutas.
                        self.pedir_fondo(cred);
                        None
                    }
                    otra => self.fatal(&repo, Pestana::Prs, otra),
                }
            }
            Llegada::Ramas { ramas, guard } => {
                drop(guard);
                self.poner_ramas(ramas);
                self.pedir_fondo(cred);
                None
            }
            Llegada::Proyecto {
                root,
                repo,
                dirs,
                ramas,
            } => {
                if self.proyecto_pedido.as_ref() == Some(&root) {
                    let k = repo.as_ref().map(clave);
                    let proyecto = (root, repo, dirs);
                    if let Some(k) = k {
                        self.proyectos.insert(k, proyecto.clone());
                    }
                    self.proyecto = Some(proyecto);
                    self.poner_ramas(ramas);
                    self.pedir_fondo(cred);
                }
                None
            }
        }
    }

    /// Si `ruta` es todavía la lista de `pestana` del repo con foco.
    fn vigente(&self, k: &str, pestana: Pestana, ruta: &str, login: Option<&str>) -> bool {
        let filtro = match pestana {
            Pestana::Prs => self.filtros.0,
            Pestana::Issues => self.filtros.1,
        };
        matches!((&self.repo, login), (Some(Some(r)), Some(l)) if clave(r) == k && filtro.ruta(r, l) == ruta)
    }

    fn lista(
        &mut self,
        k: &str,
        pestana: Pestana,
        ruta: &str,
        resp: Resp,
        login: Option<&str>,
    ) -> Option<Pide> {
        if matches!(
            resp,
            Resp::Fresh { .. } | Resp::Same | Resp::Offline | Resp::Rejected { .. }
        ) && !self.vigente(k, pestana, ruta, login)
        {
            return None;
        }
        let (body, etag, total) = match resp {
            Resp::Fresh { body, etag, total } => (body, etag, total),
            Resp::Same => {
                self.fallos.remove(&(k.into(), pestana));
                let g = self.guardados.entry(k.into()).or_default();
                g.fondo.de_la_capa(ruta, None, g.etags.get(ruta));
                match pestana {
                    Pestana::Prs => g.prs.iter_mut().for_each(|l| l.0 = Leido::ahora()),
                    Pestana::Issues => g.issues.iter_mut().for_each(|l| l.0 = Leido::ahora()),
                }
                return None;
            }
            otra => return self.fatal(k, pestana, otra),
        };
        self.fallos.remove(&(k.into(), pestana));
        let g = self.guardados.entry(k.into()).or_default();
        let fresco = Respuesta {
            etag: etag.clone(),
            body: body.clone(),
            total,
        };
        g.fondo.de_la_capa(ruta, Some(fresco), None);
        if let Some(etag) = etag {
            g.etags.insert(ruta.into(), etag);
        }
        let cuantos = |n: usize| total.unwrap_or(u32::try_from(n).unwrap_or(u32::MAX));
        match pestana {
            Pestana::Prs => {
                let mut nuevos = prs(&body);
                g.soltar_prs();
                for p in &mut nuevos {
                    if let Some(v) = g.vistos.remove(&p.number) {
                        llevar(p, &v);
                    }
                }
                let total = cuantos(nuevos.len());
                g.prs = Some((Leido::ahora(), nuevos, total));
            }
            Pestana::Issues => {
                let nuevos = issues(&body);
                let total = cuantos(nuevos.len());
                g.issues = Some((Leido::ahora(), nuevos, total));
            }
        }
        if let (Some((_, issues, _)), Some((_, prs, _))) = (g.issues.as_mut(), g.prs.as_ref()) {
            enlazar(issues, prs);
        }
        None
    }

    fn detalle(&mut self, k: &str, n: u32, parte: Parte, ruta: String, resp: Resp) -> Option<Pide> {
        // Los checks de una cabeza también le sirven al fondo.
        if parte == Parte::Checks
            && let Some(g) = self.guardados.get_mut(k)
        {
            let fresco = match &resp {
                Resp::Fresh { body, etag, total } => Some(Respuesta {
                    etag: etag.clone(),
                    body: body.clone(),
                    total: *total,
                }),
                _ => None,
            };
            if fresco.is_some() || resp == Resp::Same {
                g.fondo.de_la_capa(&ruta, fresco, g.etags.get(&ruta));
            }
        }
        let (body, etag) = match resp {
            Resp::Fresh { body, etag, .. } => (body, etag),
            Resp::Same => {
                // Las revisiones no cambiaron: su `ETag` solo va con las revisiones guardadas, así que siguen valiendo
                // también para una cabeza nueva.
                if parte == Parte::Revisiones
                    && let Some(p) = self.guardados.get_mut(k).and_then(|g| g.pr_mut(n))
                    && let Some(d) = &mut p.detalle
                {
                    d.revisado = true;
                    p.review = review(d);
                }
                return None;
            }
            Resp::Rejected { status, message } => {
                eprintln!("github: GitHub no dio una parte del detalle ({status}): {message}");
                return None;
            }
            // Sin red, el detalle se queda como estaba; el sondeo de la lista lo dice.
            Resp::Offline => return None,
            otra => return self.fatal(k, Pestana::Prs, otra),
        };
        let g = self.guardados.get_mut(k)?;
        let p = g.pr_mut(n)?;
        match parte {
            Parte::Pull => con_pull(p, &body),
            Parte::Checks => p.detalle.get_or_insert_default().checks = checks(&body),
            Parte::Revisiones => {
                let d = p.detalle.get_or_insert_default();
                d.revisiones = revisiones(&body);
                d.revisado = true;
            }
            Parte::Archivos => p.detalle.get_or_insert_default().archivos = archivos(&body),
        }
        if let Some(d) = &p.detalle {
            p.ci = ci(&d.checks);
            // Sin sus revisiones (solo lo del renglón), no se sabe.
            if d.revisado {
                p.review = review(d);
            }
        }
        if let Some(etag) = etag {
            g.etags.insert(ruta, etag);
        }
        None
    }

    /// Lo que no trae datos: sin red, un rechazo, un 401, el límite o una org que restringe la app.
    fn fatal(&mut self, k: &str, pestana: Pestana, resp: Resp) -> Option<Pide> {
        match resp {
            Resp::Offline => {
                self.fallos.insert((k.into(), pestana));
            }
            Resp::Rejected { status, message } => {
                eprintln!("github: GitHub rechazó una lista ({status}): {message}");
                if (400..500).contains(&status) {
                    let que = rechazo(k, status, &message, self.lang);
                    self.rechazos.insert((k.into(), pestana), que);
                } else {
                    self.fallos.insert((k.into(), pestana));
                }
            }
            Resp::Unauthorized => return Some(Pide::Desvincular),
            Resp::Limited { until, cuota } => self.poner_limite(until, cuota),
            Resp::Restricted { org_url } => {
                let org = k.split('/').next().unwrap_or(k).to_string();
                self.restringidos.insert(k.into(), org.clone());
                return Some(Pide::Aprobacion { org, url: org_url });
            }
            Resp::Fresh { .. } | Resp::Same => {}
        }
        None
    }

    fn estado(&self, k: &str, g: &Guardado, vinculada: bool, reloj: SystemTime) -> Estado {
        if !vinculada {
            return Estado::SinVincular;
        }
        if let Some(org) = self.restringidos.get(k) {
            return Estado::Restringida(org.clone());
        }
        if let Some(hasta) = self.limite.filter(|h| reloj < *h) {
            return Estado::Limite(hasta, Cuota::Core);
        }
        // Sin cuota de búsquedas, solo lo dice la lista de un filtro que busca.
        let busca = self.filtro().cuota() == Cuota::Search;
        if let Some(hasta) = self.limite_busqueda.filter(|h| busca && reloj < *h) {
            return Estado::Limite(hasta, Cuota::Search);
        }
        if let Some(que) = self.rechazos.get(&(k.into(), self.pestana)) {
            return Estado::Rechazo(que.clone());
        }
        let fallo = self.fallos.contains(&(k.into(), self.pestana));
        match (g.leido(self.pestana), fallo) {
            (Some(l), true) => Estado::SinRed(l.t),
            (Some(l), false) => Estado::EnVivo(l.reloj),
            (None, true) => Estado::NoContesto,
            (None, false) => Estado::Pidiendo(self.pestana),
        }
    }

    /// La capa, si está abierta y cambió desde la última que se mandó. `login` es el de la sesión, o `None` sin
    /// vincular.
    pub fn hoja(
        &mut self,
        login: Option<&str>,
        ahora: Instant,
        reloj: SystemTime,
    ) -> Option<FromPlugin> {
        if !self.abierta {
            return None;
        }
        let sheet = match &self.repo {
            // El repo del foco todavía se está leyendo.
            None => return None,
            Some(None) => no_esta(self.lang),
            Some(Some(repo)) => {
                let k = clave(repo);
                let vacio = Guardado::default();
                let g = self.guardados.get(&k).unwrap_or(&vacio);
                let carga = Carga {
                    estado: self.estado(&k, g, login.is_some(), reloj),
                    ahora,
                    reloj,
                    login,
                };
                capa(
                    repo,
                    g,
                    self.pestana,
                    self.filtro(),
                    self.elegido(),
                    &carga,
                    self.lang,
                )
            }
        };
        // R-19: que pase el tiempo no reenvía la capa (la app cuenta «hace N s» desde `since`); que GitHub conteste,
        // 200 o 304, sí, porque mueve `since`.
        if self.enviada.as_ref() == Some(&sheet) {
            return None;
        }
        self.enviada = Some(sheet.clone());
        Some(FromPlugin::Layer {
            id: CAPA.into(),
            anchor: Anchor::Center,
            sheet,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver};

    use serde_json::json;

    use std::time::UNIX_EPOCH;

    use serde_json::Value;
    use tsuba_plugin::{Art, Block, Conn, Load, Split, Tone};

    use super::capa::{conn, hh_mm, hora_local, local};
    use super::github::{Ci, Pr, Review};
    use super::*;
    use crate::api::tests::servidor_rutas;

    pub(crate) fn fixture(nombre: &str) -> &'static str {
        match nombre {
            "pulls" => include_str!("../../tests/datos/pulls.json"),
            "search-prs" => include_str!("../../tests/datos/search-prs.json"),
            "pull-318" => include_str!("../../tests/datos/pull-318.json"),
            "check-runs" => include_str!("../../tests/datos/check-runs.json"),
            "reviews" => include_str!("../../tests/datos/reviews.json"),
            "files" => include_str!("../../tests/datos/files.json"),
            "issues" => include_str!("../../tests/datos/issues.json"),
            _ => panic!("no hay fixture {nombre}"),
        }
    }

    pub(super) fn json(nombre: &str) -> Value {
        serde_json::from_str(fixture(nombre)).unwrap()
    }

    /// Lo que contesta un GitHub falso para el repo `o/r`, con su `ETag`.
    pub(crate) fn github(ruta: &str) -> (String, String) {
        let ok = |nombre: &str| {
            (
                format!("HTTP/1.1 200 OK\r\netag: \"{nombre}\""),
                fixture(nombre).to_string(),
            )
        };
        if ruta == "/repos/o/r" {
            (
                "HTTP/1.1 200 OK".into(),
                r#"{"default_branch":"main","allow_squash_merge":true,"allow_merge_commit":true,"allow_rebase_merge":true}"#.into(),
            )
        } else if ruta.contains("review:approved") {
            // Ningún PR aprobado: las pruebas de «aprobado» (R-25) traen su propia búsqueda.
            (
                "HTTP/1.1 200 OK\r\netag: \"aprobados\"".into(),
                r#"{"total_count":0,"items":[]}"#.into(),
            )
        } else if ruta.starts_with("/search/issues") {
            ok("search-prs")
        } else if ruta.starts_with("/repos/o/r/pulls?") {
            ok("pulls")
        } else if ruta.starts_with("/repos/o/r/issues?") {
            ok("issues")
        } else if ruta == "/repos/o/r/pulls/318" {
            ok("pull-318")
        } else if ruta.starts_with("/repos/o/r/commits/aaa318/check-runs") {
            ok("check-runs")
        } else if ruta.starts_with("/repos/o/r/pulls/318/reviews") {
            ok("reviews")
        } else if ruta.starts_with("/repos/o/r/pulls/318/files") {
            ok("files")
        } else {
            (
                "HTTP/1.1 404 Not Found".into(),
                r#"{"message":"Not Found"}"#.into(),
            )
        }
    }

    fn repo() -> Repo {
        Repo {
            root: "/tmp/r".into(),
            owner: "o".into(),
            name: "r".into(),
        }
    }

    pub(crate) fn token() -> Secret {
        Secret("ghp_prueba".into())
    }

    /// Una capa abierta contra `base` (un servidor falso), sin sondeo propio: las pruebas llaman a `pedir`.
    pub(crate) fn datos(base: &str) -> (Datos, Receiver<Llegada>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let mut d = Datos::new(base.into(), Duration::from_secs(3600), move |ll| {
            let _ = tx.lock().unwrap().send(ll);
        });
        d.poner_repo(Some(repo()));
        (d, rx)
    }

    #[test]
    fn what_an_action_says_follows_the_hello() {
        let (mut d, _rx) = datos("http://127.0.0.1:9");
        d.lang = "en";
        let dice = |d: &mut Datos, resp| d.de_accion("o/r", resp).err().and_then(|(que, _)| que);
        assert_eq!(
            dice(&mut d, Resp::Offline).as_deref(),
            Some("GitHub didn't respond")
        );
        // Un 2xx que no es JSON es que GitHub no contestó (R-17); lo que dice GitHub va como llega.
        let no_json = Resp::Rejected {
            status: 200,
            message: "la respuesta no es JSON".into(),
        };
        assert_eq!(
            dice(&mut d, no_json).as_deref(),
            Some("GitHub didn't respond")
        );
        let conflicto = Resp::Rejected {
            status: 409,
            message: "Head branch was modified".into(),
        };
        assert_eq!(
            dice(&mut d, conflicto).as_deref(),
            Some("Head branch was modified")
        );
    }

    /// Lo que vuelve de los hilos, aplicado, hasta que no quede ninguno en curso: cada uno tiene su llave en `encurso` hasta
    /// que se aplica lo suyo. Un silencio no basta: con la máquina cargada, un `git` tarda más que cualquier espera corta.
    pub(crate) fn aplicar_todo(d: &mut Datos, rx: &Receiver<Llegada>) -> Vec<Pide> {
        let t = token();
        let mut pide = Vec::new();
        loop {
            let llegada = if d.encurso.vacio() {
                rx.try_recv().ok()
            } else {
                Some(
                    rx.recv_timeout(Duration::from_secs(10))
                        .expect("un hilo no contestó"),
                )
            };
            let Some(ll) = llegada else { return pide };
            pide.extend(d.aplicar(ll, Some((&t, "ana"))));
        }
    }

    pub(crate) fn split(m: Option<FromPlugin>) -> Split {
        match m {
            Some(FromPlugin::Layer { id, anchor, sheet }) => {
                assert_eq!((id.as_str(), anchor), (CAPA, Anchor::Center));
                *sheet.split.expect("la capa es partida")
            }
            otra => panic!("se esperaba una capa: {otra:?}"),
        }
    }

    /// Un PR mínimo, como el de una lista.
    pub(crate) fn pr(n: u32) -> Pr {
        Pr {
            number: n,
            title: format!("PR {n}"),
            author: "luis".into(),
            creado: UNIX_EPOCH,
            added: 0,
            removed: 0,
            ci: Ci::Nada,
            review: Review::Nada,
            head: "rama".into(),
            base: "main".into(),
            body: String::new(),
            detalle: None,
            pedido: None,
        }
    }

    #[test]
    fn prs_map_ci_and_reviews() {
        let (base, _pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let g = &d.guardados["o/r"];
        let (_, lista, total) = g.prs.as_ref().unwrap();
        assert_eq!(*total, 4);
        let p = &lista[0];
        assert_eq!(p.number, 318);
        assert_eq!(p.ci, Ci::Falla("lint".into()));
        assert_eq!(p.review, Review::Aprobado);
        assert_eq!((p.added, p.removed), (340, 58));
        assert_eq!(
            (p.head.as_str(), p.base.as_str()),
            ("feat/vendedor-recibos", "main")
        );
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let item = &s.list.items[0];
        assert_eq!(item.number, "#318");
        assert_eq!(item.badge, Some(("CI falla".into(), Tone::Rust)));
        assert!(item.selected);
        assert!(item.meta.starts_with("luis · "), "{}", item.meta);
        assert!(item.meta.ends_with(" · +340 −58"), "{}", item.meta);
        // El 309: este GitHub falso no tiene lo de su renglón, y sin ello va sin marca ni +/−; no se inventa.
        assert_eq!(s.list.items[1].badge, None);
        assert!(
            !s.list.items[1].meta.contains('+'),
            "{}",
            s.list.items[1].meta
        );
        // El detalle: la CI paso a paso, las revisiones, los cambios y la descripción.
        let top = s.detail.top.as_ref().unwrap();
        assert_eq!(top.meta, ["PR", "luis", "feat/vendedor-recibos → main"]);
        assert_eq!(top.title, "Recibos por vendedor");
        let fila = |left: &str| {
            s.detail.blocks.iter().find_map(|b| match b {
                Block::Row {
                    left: l,
                    right,
                    tone,
                    ..
                } if l == left => Some((right.clone(), tone.clone())),
                _ => None,
            })
        };
        assert_eq!(fila("lint"), Some(("falla".into(), Tone::Rust)));
        assert_eq!(fila("tests"), Some(("pasa".into(), Tone::Green)));
        assert_eq!(fila("build"), Some(("corriendo".into(), Tone::Dim)));
        assert_eq!(fila("leo"), Some(("aprobó".into(), Tone::Green)));
        assert_eq!(fila("javier"), Some(("pendiente".into(), Tone::Amber)));
        assert_eq!(fila("2 archivos más"), Some(("+38 −46".into(), Tone::Dim)));
        assert!(s.detail.blocks.contains(&Block::Section {
            title: "Cambios · +340 −58".into()
        }));
        // El cuerpo va entero, como lo manda GitHub, después de las secciones.
        let [.., Block::Section { title }, Block::Md { text, repo }] = s.detail.blocks.as_slice()
        else {
            panic!("{:?}", s.detail.blocks)
        };
        let pull: Value = serde_json::from_str(fixture("pull-318")).unwrap();
        assert_eq!(
            (title.as_str(), text),
            ("Descripción", &github::texto(&pull, "body"))
        );
        assert!(text.contains("#301"), "{text}");
        assert_eq!(repo.as_deref(), Some("o/r"));
        let botones: Vec<(&str, &str, Option<&str>)> = s
            .detail
            .buttons
            .iter()
            .map(|b| (b.text.as_str(), b.button.as_str(), b.off.as_deref()))
            .collect();
        assert_eq!(
            botones,
            [
                ("Revisar en worktree", "revisar:318", None),
                ("Aprobar", "aprobar:318:aaa318", None),
                // «Fusionar» se apaga y dice por qué (spec 5.1).
                ("Fusionar", "fusionar:318", Some("La CI falla")),
            ]
        );
        assert!(s.detail.buttons[2].primary);
        assert_eq!(
            s.art,
            Art {
                kanji: None,
                ring: true,
                image: Some("casco".into())
            }
        );
    }

    /// Lo que se ve en la capa de un issue y de un PR con `body`, después de pedírselos a un GitHub falso.
    fn con_cuerpo(body: &str, lang: &'static str) -> [Split; 2] {
        let body = json!(body);
        let (base, _pedidos) = servidor_rutas(move |ruta| {
            let issue = json!({"number": 304, "title": "Reembolsos", "labels": [], "body": body,
                "created_at": "2026-12-08T09:00:00Z"});
            let pr = json!({"number": 318, "title": "Recibos", "user": {"login": "luis"}, "body": body,
                "created_at": "2026-12-08T09:00:00Z", "head": {"ref": "x", "sha": "aaa318"}, "base": {"ref": "main"}});
            let dice = if ruta.starts_with("/repos/o/r/issues?") {
                json!([issue])
            } else if ruta.starts_with("/search/issues") {
                json!({"total_count": 1, "items": [pr]})
            } else if ruta == "/repos/o/r/pulls/318" {
                pr
            } else {
                return github(ruta);
            };
            ("HTTP/1.1 200 OK".into(), dice.to_string())
        });
        let t = token();
        [Pestana::Issues, Pestana::Prs].map(|pestana| {
            let (mut d, rx) = datos(&base);
            d.lang = lang;
            d.abrir(pestana);
            d.pedir(Some((&t, "ana")), false);
            aplicar_todo(&mut d, &rx);
            let hoja = d.hoja(Some("ana"), Instant::now(), SystemTime::now());
            let linea = tsuba_plugin::encode(hoja.as_ref().expect("una capa"));
            assert!(linea.len() <= tsuba_plugin::MAX_LINE, "{}", linea.len());
            // Lo que la app lee de esa línea.
            split(tsuba_plugin::decode(&linea).ok())
        })
    }

    /// Los textos de los `Md` del detalle.
    fn mds(s: &Split) -> Vec<&str> {
        let blocks = s.detail.blocks.iter();
        blocks
            .filter_map(|b| match b {
                Block::Md { text, repo } => {
                    assert_eq!(repo.as_deref(), Some("o/r"));
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_whole_body_goes() {
        // Con sus renglones, sus comentarios y más largo que lo que antes se mostraba, hasta el tope.
        let frase = "## Objetivo\r\n\r\n<!-- nota -->\r\nLa fecha y la copia, con `código` (#2142).\r\n\r\n";
        let largo = frase.repeat(tsuba_plugin::MAX_MD / frase.len());
        for s in con_cuerpo(&largo, "es") {
            assert_eq!(mds(&s), [largo.as_str()]);
        }
        // De más: se corta en una letra entera, y aparte va el enlace a lo demás.
        let enorme = format!("a{}", "ñ".repeat(60_000));
        for (lang, dice) in [("es", "Sigue en GitHub."), ("en", "More on GitHub.")] {
            let [issue, pr] = con_cuerpo(&enorme, lang);
            for (s, url) in [(issue, "issues/304"), (pr, "pull/318")] {
                let [texto, sigue] = mds(&s)[..] else {
                    panic!("{:?}", mds(&s).len())
                };
                assert!(enorme.starts_with(texto));
                assert_eq!(texto.len(), tsuba_plugin::MAX_MD - 1);
                assert_eq!(sigue, format!("[{dice}](https://github.com/o/r/{url})"));
            }
        }
        // Lo que más crece al escribirse cabe en una línea del protocolo (lo mide `con_cuerpo`).
        for s in con_cuerpo(&"\u{1}".repeat(70_000), "es") {
            assert_eq!(mds(&s).len(), 2);
        }
        // Uno vacío no deja nada, ni su título.
        for s in con_cuerpo(" \r\n", "es") {
            assert!(mds(&s).is_empty());
            let descripcion = Block::Section {
                title: "Descripción".into(),
            };
            assert!(!s.detail.blocks.contains(&descripcion));
        }
    }

    #[test]
    fn a_304_keeps_the_cache() {
        let (base, pedidos) = servidor_rutas(|ruta| {
            if ruta.starts_with("/repos/o/r/issues?") {
                (
                    "HTTP/1.1 200 OK\r\netag: \"i1\"".into(),
                    fixture("issues").into(),
                )
            } else {
                ("HTTP/1.1 304 Not Modified".into(), String::new())
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let primera = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(primera.list.items.len(), 2);
        // La lista y, ya con ella, el repo.
        assert_eq!(pedidos.try_iter().count(), 2);
        // El sondeo: el servidor contesta 304 a todo lo que trae su ETag.
        let (base2, pedidos2) =
            servidor_rutas(|_| ("HTTP/1.1 304 Not Modified".into(), String::new()));
        d.api = base2;
        d.pedir(Some((&t, "ana")), true);
        aplicar_todo(&mut d, &rx);
        let pedido = pedidos2
            .try_iter()
            .find(|p| p.contains(" /repos/o/r/issues?"))
            .unwrap();
        assert!(pedido.contains("if-none-match: \"i1\"\r\n"), "{pedido}");
        assert_eq!(d.guardados["o/r"].issues.as_ref().unwrap().1.len(), 2);
        // Lo que el 304 sí manda, la capa con su `since` nuevo, lo prueba `a_poll_with_304_sends_one_layer_with_a_new_since`.
    }

    #[test]
    fn first_open_is_loading_then_ready() {
        let (base, _pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.list.state, Load::Loading);
        assert_eq!(s.detail.state, Load::Loading);
        assert_eq!(
            s.conn,
            Conn {
                text: "pidiendo issues…".into(),
                tone: Tone::Dim,
                hollow: true,
                since: None
            }
        );
        // Lo que no depende de GitHub ya está: los filtros y los botones.
        let filtros: Vec<(&str, bool)> = s
            .list
            .filters
            .iter()
            .map(|c| (c.text.as_str(), c.pressed))
            .collect();
        assert_eq!(
            filtros,
            [
                ("Asignados a ti", true),
                ("Sin asignar", false),
                ("Todos", false)
            ]
        );
        let botones: Vec<&str> = s.detail.buttons.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(botones, ["GitHub", "Empezar aquí", "Empezar en worktree"]);
        aplicar_todo(&mut d, &rx);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(
            (&s.list.state, &s.detail.state),
            (&Load::Ready, &Load::Ready)
        );
        // R-19: «en vivo» con la época de la lectura; la app cuenta los segundos.
        let ahora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let since = s.conn.since.expect("en vivo lleva su época");
        assert!(since <= ahora && since + 2 >= ahora, "{since} {ahora}");
        assert_eq!(
            s.conn,
            Conn {
                text: "en vivo".into(),
                tone: Tone::Green,
                hollow: false,
                since: Some(since)
            }
        );
        let tabs: Vec<(&str, u32, bool)> = s
            .tabs
            .iter()
            .map(|t| (t.text.as_str(), t.count, t.active))
            .collect();
        assert_eq!(tabs, [("PR", 0, false), ("Issues", 2, true)]);
        let item = &s.list.items[0];
        assert_eq!(
            (item.number.as_str(), item.button.as_str()),
            ("#304", "issue:304")
        );
        assert!(
            item.meta.starts_with("pagos · prioridad alta · hace "),
            "{}",
            item.meta
        );
        let top = s.detail.top.as_ref().unwrap();
        assert_eq!(top.chips, ["pagos", "prioridad alta"]);
        assert_eq!(top.number, "#304");
        let botones: Vec<&str> = s.detail.buttons.iter().map(|b| b.button.as_str()).collect();
        assert_eq!(botones, ["github:304", "aqui:304", "worktree:304"]);
        // «GitHub» abre la página del issue.
        assert_eq!(
            d.clic("github:304", Some((&t, "ana"))),
            [FromPlugin::OpenUrl {
                url: "https://github.com/o/r/issues/304".into()
            }]
        );
    }

    #[test]
    fn offline_keeps_the_cache_and_its_age() {
        // Un puerto cerrado: sin red.
        let cerrado = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", cerrado.local_addr().unwrap());
        drop(cerrado);
        let (mut d, rx) = datos(&base);
        let t0 = Instant::now();
        let guardado = Guardado {
            prs: Some((
                Leido {
                    t: t0,
                    reloj: SystemTime::now(),
                },
                vec![pr(318)],
                1,
            )),
            ..Guardado::default()
        };
        d.guardados.insert("o/r".into(), guardado);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), true);
        aplicar_todo(&mut d, &rx);
        let doce = t0 + Duration::from_secs(12 * 60);
        assert_eq!(
            conn(&Estado::SinRed(t0), doce, "es"),
            Conn {
                text: "sin red · lo de hace 12 min".into(),
                tone: Tone::Dim,
                hollow: false,
                since: None
            }
        );
        let s = split(d.hoja(Some("ana"), doce, SystemTime::now()));
        assert_eq!(s.conn.text, "sin red · lo de hace 12 min");
        assert_eq!(s.list.state, Load::Ready);
        assert_eq!(s.list.items[0].number, "#318");
        let off = |texto: &str| {
            s.detail
                .buttons
                .iter()
                .find(|b| b.text == texto)
                .unwrap()
                .off
                .clone()
        };
        assert_eq!(off("Aprobar"), Some("Sin red".into()));
        assert_eq!(off("Fusionar"), Some("Sin red".into()));
    }

    #[test]
    fn offline_without_cache_fails_with_retry() {
        let cerrado = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", cerrado.local_addr().unwrap());
        drop(cerrado);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let falla = Load::Failed {
            retry: REINTENTAR.into(),
        };
        assert_eq!((&s.list.state, &s.detail.state), (&falla, &falla));
        assert_eq!(
            s.conn,
            Conn {
                text: "GitHub no contestó".into(),
                tone: Tone::Rust,
                hollow: false,
                since: None
            }
        );
        // «Reintentar» vuelve a pedir: el esqueleto otra vez, y esta vez GitHub contesta.
        let (base, pedidos) = servidor_rutas(github);
        d.api = base;
        assert!(d.clic(REINTENTAR, Some((&t, "ana"))).is_empty());
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.list.state, Load::Loading);
        assert_eq!(s.conn.text, "pidiendo issues…");
        aplicar_todo(&mut d, &rx);
        let rutas: Vec<String> = pedidos
            .try_iter()
            .map(|p| p.split(' ').nth(1).unwrap().to_string())
            .collect();
        // La lista una vez y, ya con ella, el repo.
        assert_eq!(
            rutas,
            [
                "/repos/o/r/issues?state=open&assignee=ana&per_page=50",
                "/repos/o/r"
            ]
        );
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.list.state, Load::Ready);
    }

    #[test]
    fn rate_limited_stops_polling() {
        // 10:40 de hoy en la zona de esta máquina, sea cual sea: la prueba no depende de la zona (R-9).
        let mut tm = local(SystemTime::now()).unwrap();
        (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (10, 40, 0, -1);
        // SAFETY: `mktime` solo lee y normaliza `tm`, que vive durante la llamada.
        let secs = unsafe { libc::mktime(&mut tm) };
        let diez_cuarenta = UNIX_EPOCH + Duration::from_secs(u64::try_from(secs).unwrap());
        assert_eq!(
            conn(
                &Estado::Limite(diez_cuarenta, Cuota::Core),
                Instant::now(),
                "es"
            ),
            Conn {
                text: "límite de GitHub · vuelve 10:40".into(),
                tone: Tone::Amber,
                hollow: false,
                since: None
            }
        );
        assert_eq!(hh_mm(9, 5), "09:05");
        // GitHub dice que la cuota vuelve en una hora: hasta entonces, nada.
        let reset = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        let (base, pedidos) = servidor_rutas(move |_| {
            (
                format!(
                    "HTTP/1.1 403 Forbidden\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: {reset}"
                ),
                r#"{"message":"API rate limit exceeded"}"#.into(),
            )
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos.try_iter().count(), 1);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let vuelve = hora_local(UNIX_EPOCH + Duration::from_secs(reset));
        assert_eq!(s.conn.text, format!("límite de GitHub · vuelve {vuelve}"));
        for _ in 0..3 {
            d.pedir(Some((&t, "ana")), true);
            assert!(d.clic("tab:prs", Some((&t, "ana"))).is_empty());
            assert!(d.clic(REINTENTAR, Some((&t, "ana"))).is_empty());
        }
        // Nada vuelve de GitHub; solo el `git status` del checkout, que no es de GitHub.
        thread::sleep(Duration::from_millis(300));
        assert!(rx.try_iter().all(|ll| matches!(ll, Llegada::Arbol { .. })));
        assert_eq!(pedidos.try_iter().count(), 0);
    }

    #[test]
    fn rate_limited_resumes_after_reset() {
        // Ruling R-26: pasada la hora que dio GitHub, el sondeo vuelve solo.
        let (base, pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        // Antes de la hora, un `Tic` no pide nada.
        d.limite = Some(SystemTime::now() + Duration::from_secs(3600));
        assert_eq!(d.aplicar(Llegada::Tic, Some((&t, "ana"))), None);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(rutas_de(&pedidos), Vec::<String>::new());
        // Ya vencida: `a_pedir` deja salir el pedido y suelta el límite.
        d.limite = Some(SystemTime::now() - Duration::from_secs(1));
        assert!(d.a_pedir(Some((&t, "ana"))).is_some());
        assert_eq!(d.limite, None);
        // Y un `Tic` de verdad le pide los issues al servidor falso, y llegan.
        d.limite = Some(SystemTime::now() - Duration::from_secs(1));
        assert_eq!(d.aplicar(Llegada::Tic, Some((&t, "ana"))), None);
        assert_eq!(d.limite, None);
        aplicar_todo(&mut d, &rx);
        assert!(
            rutas_de(&pedidos).iter().any(|r| r.contains("/issues")),
            "el sondeo no volvió a pedir"
        );
        assert!(d.guardados.get("o/r").is_some_and(|g| g.issues.is_some()));
    }

    #[test]
    fn a_401_asks_to_unlink_and_shows_unlinked() {
        let (base, _pedidos) = servidor_rutas(|_| {
            (
                "HTTP/1.1 401 Unauthorized".into(),
                r#"{"message":"Bad credentials"}"#.into(),
            )
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        assert_eq!(aplicar_todo(&mut d, &rx), [Pide::Desvincular]);
        // Sin token, la capa lo dice y no pide nada.
        d.pedir(None, true);
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        let s = split(d.hoja(None, Instant::now(), SystemTime::now()));
        assert_eq!(
            s.conn,
            Conn {
                text: "sin vincular".into(),
                tone: Tone::Dim,
                hollow: true,
                since: None
            }
        );
        assert_eq!(
            s.detail.blocks,
            [Block::Say {
                text: "Vincular en Ajustes".into()
            }]
        );
        assert!(s.detail.buttons.is_empty() && s.list.items.is_empty());
    }

    #[test]
    fn a_restricted_org_asks_for_approval() {
        let restringida = json!({
            "message": "Although you appear to have the correct authorization credentials, the `o` organization has \
                enabled OAuth App access restrictions, meaning that data access to third-parties is limited.",
            "documentation_url": "https://docs.github.com/articles/restricting-access-to-your-organization-s-data/"
        });
        let (base, pedidos) =
            servidor_rutas(move |_| ("HTTP/1.1 403 Forbidden".into(), restringida.to_string()));
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        assert_eq!(
            aplicar_todo(&mut d, &rx),
            [Pide::Aprobacion {
                org: "o".into(),
                url: "https://github.com/o".into()
            }]
        );
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.conn.text, "o todavía no aprueba la app");
        assert_eq!(
            s.detail
                .buttons
                .iter()
                .map(|b| (b.text.as_str(), b.button.as_str()))
                .collect::<Vec<_>>(),
            [("Pedir aprobación", APROBACION), ("Reintentar", REINTENTAR)]
        );
        // Dice también que un token sirve (Review Focus 2).
        assert_eq!(
            s.detail.blocks,
            [Block::Say {
                text: "La org o todavía no aprueba la app de Tsuba. Pide la aprobación o usa un token en Ajustes."
                    .into()
            }]
        );
        // Ese repo ya no se pregunta.
        pedidos.try_iter().count();
        d.pedir(Some((&t, "ana")), true);
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // «Reintentar» lo vuelve a preguntar (la org pudo aprobar la app entretanto).
        d.clic(REINTENTAR, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        assert_eq!(rutas_de(&pedidos).len(), 1);
    }

    /// Un servidor que contesta `cabeza` y `cuerpo` a todo.
    fn siempre(cabeza: &'static str, cuerpo: &'static str) -> (String, Receiver<String>) {
        servidor_rutas(move |_| (cabeza.into(), cuerpo.into()))
    }

    #[test]
    fn a_4xx_is_a_refusal_and_is_not_asked_again() {
        let t = token();
        let cred = Some((&t, "ana"));
        // Un 404 (o un 422) es un token que no ve el repo: ni «sin red» ni «GitHub no contestó».
        for (cabeza, cuerpo, dice) in [
            (
                "HTTP/1.1 404 Not Found",
                r#"{"message":"Not Found"}"#,
                "Este token no ve o/r",
            ),
            (
                "HTTP/1.1 422 Unprocessable Entity",
                r#"{"message":"Validation Failed"}"#,
                "Este token no ve o/r",
            ),
            // Otro 403 (SAML, por ejemplo) dice lo que dice GitHub.
            (
                "HTTP/1.1 403 Forbidden",
                r#"{"message":"Resource protected by organization SAML enforcement."}"#,
                "Resource protected by organization SAML enforcement.",
            ),
        ] {
            let (base, pedidos) = siempre(cabeza, cuerpo);
            let (mut d, rx) = datos(&base);
            d.abrir(Pestana::Prs);
            d.pedir(cred, false);
            aplicar_todo(&mut d, &rx);
            assert_eq!(rutas_de(&pedidos).len(), 1, "{cabeza}");
            let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
            assert_eq!(
                s.conn,
                Conn {
                    text: "sin acceso".into(),
                    tone: Tone::Rust,
                    hollow: false,
                    since: None
                },
                "{cabeza}"
            );
            assert_eq!(s.detail.blocks, [Block::Say { text: dice.into() }]);
            assert_eq!(
                s.detail
                    .buttons
                    .iter()
                    .map(|b| (b.text.as_str(), b.button.as_str()))
                    .collect::<Vec<_>>(),
                [("Reintentar", REINTENTAR)]
            );
            // El sondeo ya no la pide; «Reintentar» sí, una vez.
            d.aplicar(Llegada::Tic, cred);
            d.pedir(cred, true);
            thread::sleep(Duration::from_millis(200));
            assert!(rutas_de(&pedidos).is_empty(), "{cabeza}");
            d.clic(REINTENTAR, cred);
            aplicar_todo(&mut d, &rx);
            assert_eq!(rutas_de(&pedidos).len(), 1, "{cabeza}");
            // Otra cuenta lo olvida.
            d.olvidar();
            d.pedir(cred, false);
            aplicar_todo(&mut d, &rx);
            assert_eq!(rutas_de(&pedidos).len(), 1, "{cabeza}");
        }
        // Un 5xx sigue siendo «GitHub no contestó», y se vuelve a pedir.
        let (base, pedidos) = siempre("HTTP/1.1 502 Bad Gateway", "");
        let (mut d, rx) = datos(&base);
        d.abrir(Pestana::Prs);
        d.pedir(cred, false);
        aplicar_todo(&mut d, &rx);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.conn.text, "GitHub no contestó");
        d.pedir(cred, true);
        aplicar_todo(&mut d, &rx);
        assert_eq!(rutas_de(&pedidos).len(), 2);
    }

    #[test]
    fn a_search_limit_stops_only_searches() {
        let reset = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        let (base, pedidos) = servidor_rutas(move |ruta| {
            if ruta.starts_with("/search/") {
                (
                    format!(
                        "HTTP/1.1 403 Forbidden\r\nx-ratelimit-resource: search\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: {reset}"
                    ),
                    r#"{"message":"API rate limit exceeded"}"#.into(),
                )
            } else {
                github(ruta)
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        let cred = Some((&t, "ana"));
        // «Esperan tu revisión» es una búsqueda: se acaba su cuota y la capa lo dice.
        d.abrir(Pestana::Prs);
        d.pedir(cred, false);
        aplicar_todo(&mut d, &rx);
        assert_eq!(d.limite, None);
        assert!(d.limite_busqueda.is_some());
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert!(s.conn.text.starts_with("límite de GitHub"), "{:?}", s.conn);
        rutas_de(&pedidos);
        // «Todos» es `/pulls`: se pide, y su detalle y sus renglones también; la búsqueda de aprobados, no.
        d.clic("f:prs", cred);
        aplicar_todo(&mut d, &rx);
        let rutas = rutas_de(&pedidos);
        assert!(
            rutas.iter().any(|r| r.starts_with("/repos/o/r/pulls?")),
            "{rutas:?}"
        );
        assert!(
            rutas.iter().any(|r| r == "/repos/o/r/pulls/318"),
            "{rutas:?}"
        );
        assert!(
            !rutas.iter().any(|r| r.starts_with("/search/")),
            "{rutas:?}"
        );
        // La capa está en vivo, y «Aprobar» y «Fusionar» no se apagan por el límite de búsquedas.
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.conn.tone, Tone::Green, "{:?}", s.conn);
        let aprobar = s
            .detail
            .buttons
            .iter()
            .find(|b| b.button == "aprobar:318:aaa318");
        assert_eq!(aprobar.map(|b| b.off.clone()), Some(None));
        // El fondo pide lo de `/pulls` y deja las búsquedas.
        d.foco = Some("/tmp/r".into());
        d.pedir_fondo(cred);
        aplicar_todo(&mut d, &rx);
        let rutas = rutas_de(&pedidos);
        assert!(
            !rutas.iter().any(|r| r.starts_with("/search/")),
            "{rutas:?}"
        );
    }

    #[test]
    fn a_poll_with_304_sends_one_layer_with_a_new_since() {
        let (base, _pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let (t0, r0) = (Instant::now(), SystemTime::now());
        let antes = split(d.hoja(Some("ana"), t0, r0));
        // Un tic 4 s después: se pregunta, y mientras no contesta la capa no cambia.
        let (base, pedidos) =
            servidor_rutas(|_| ("HTTP/1.1 304 Not Modified".into(), String::new()));
        d.api = base;
        let cuatro = Duration::from_secs(4);
        assert_eq!(d.aplicar(Llegada::Tic, Some((&t, "ana"))), None);
        assert_eq!(d.hoja(Some("ana"), t0 + cuatro, r0 + cuatro), None);
        // Llega el 304 (más de un segundo después de la lectura anterior): una capa, con `since` nuevo y lo demás
        // igual. «hace N s» cuenta desde la última vez que GitHub contestó, 200 o 304.
        thread::sleep(Duration::from_millis(1100));
        aplicar_todo(&mut d, &rx);
        assert_eq!(pedidos.try_iter().count(), 1);
        let mut despues = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let (s0, s1) = (antes.conn.since.unwrap(), despues.conn.since.unwrap());
        assert!(s1 > s0, "{s0} {s1}");
        despues.conn.since = antes.conn.since;
        assert_eq!(despues, antes);
        // Y nada más hasta el siguiente cambio.
        assert_eq!(d.hoja(Some("ana"), Instant::now(), SystemTime::now()), None);
    }

    #[test]
    fn a_new_account_forgets_restrictions_and_limits() {
        let restringida =
            r#"{"message":"the `o` organization has enabled OAuth App access restrictions"}"#;
        let (base, _pedidos) =
            servidor_rutas(move |_| ("HTTP/1.1 403 Forbidden".into(), restringida.into()));
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        assert_eq!(aplicar_todo(&mut d, &rx).len(), 1);
        d.limite = Some(SystemTime::now() + Duration::from_secs(3600));
        let (base, pedidos) = servidor_rutas(github);
        d.api = base;
        // Otro token de la misma persona: uno personal, que la org no restringe.
        d.olvidar();
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let rutas: Vec<String> = pedidos
            .try_iter()
            .map(|p| p.split(' ').nth(1).unwrap().to_string())
            .collect();
        assert_eq!(
            rutas,
            [
                "/repos/o/r/issues?state=open&assignee=ana&per_page=50",
                "/repos/o/r"
            ]
        );
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.conn.text, "en vivo");
        assert_eq!(s.list.items.len(), 2);
    }

    #[test]
    fn a_late_answer_for_the_old_account_is_dropped() {
        let (base, _pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        // La lista, no el `git status` del checkout, que también vuelve con los issues a la vista.
        let mut llegadas = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(5)).ok());
        let es_lista = |ll: &Llegada| matches!(ll, Llegada::Lista { .. });
        let tarde = llegadas.find(es_lista).unwrap();
        d.olvidar();
        assert_eq!(d.aplicar(tarde, Some((&t, "ana"))), None);
        assert!(d.guardados.get("o/r").is_none_or(|g| g.issues.is_none()));
        // La cuenta nueva pide lo suyo ya, sin esperar al siguiente tic.
        let nueva = llegadas.find(es_lista).unwrap();
        assert_eq!(d.aplicar(nueva, Some((&t, "ana"))), None);
        assert!(d.guardados["o/r"].issues.is_some());
    }

    #[test]
    fn a_filter_change_asks_its_list() {
        let (base, pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        assert!(d.clic("f:issues", Some((&t, "ana"))).is_empty());
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        // Lo del filtro anterior no se muestra bajo el nuevo.
        assert_eq!(s.list.state, Load::Loading);
        aplicar_todo(&mut d, &rx);
        let rutas: Vec<String> = pedidos
            .try_iter()
            .map(|p| p.split(' ').nth(1).unwrap().to_string())
            .filter(|r| r != "/repos/o/r")
            .collect();
        // Asignados a ti va con el login (la API no documenta `@me` ahí) y Todos va sin `assignee` (`*` sería «con
        // alguien asignado»).
        assert_eq!(
            rutas,
            [
                "/repos/o/r/issues?state=open&assignee=ana&per_page=50",
                "/repos/o/r/issues?state=open&per_page=50"
            ]
        );
        assert_eq!(
            Filtro::SinAsignar.ruta(&repo(), "ana"),
            "/repos/o/r/issues?state=open&assignee=none&per_page=50"
        );
        assert_eq!(
            Filtro::Revision.ruta(&repo(), "ana"),
            "/search/issues?q=is:pr+is:open+review-requested:@me+repo:o/r&per_page=50"
        );
        assert_eq!(
            Filtro::Tuyos.ruta(&repo(), "ana"),
            "/search/issues?q=is:pr+is:open+author:@me+repo:o/r&per_page=50"
        );
        assert_eq!(
            Filtro::TodosPr.ruta(&repo(), "ana"),
            "/repos/o/r/pulls?state=open&per_page=50"
        );
    }

    #[test]
    fn approve_and_review_act_only_on_what_is_listed_and_on() {
        let (base, pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        d.guardados.insert(
            "o/r".into(),
            Guardado {
                prs: Some((Leido::ahora(), vec![pr(318)], 1)),
                ..Guardado::default()
            },
        );
        let t = token();
        d.abrir(Pestana::Prs);
        // Un id inventado (o de otra lista) no actúa.
        for boton in ["aprobar:999:aaa999", "revisar:999"] {
            assert!(d.clic(boton, Some((&t, "ana"))).is_empty());
        }
        // Sin red, «Aprobar» está apagado: su clic tampoco actúa.
        d.fallos.insert(("o/r".into(), Pestana::Prs));
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.detail.buttons[1].off.as_deref(), Some("Sin red"));
        assert!(d.clic("aprobar:318:aaa318", Some((&t, "ana"))).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos.try_iter().count(), 0);
        // Con red, el mismo clic sí aprueba: la prueba no pasa por no mandar nunca nada.
        d.fallos.clear();
        // Sin la cabeza que se vio, no: la aprobación es de un commit (y el botón espera al detalle).
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(
            (
                s.detail.buttons[1].button.as_str(),
                s.detail.buttons[1].off.as_deref()
            ),
            ("aprobar:318", Some("Leyendo GitHub…"))
        );
        d.clic("aprobar:318", Some((&t, "ana")));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        d.clic("aprobar:318:aaa318", Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        assert!(
            pedidos
                .try_iter()
                .any(|p| p.starts_with("post /repos/o/r/pulls/318/reviews "))
        );
    }

    #[test]
    fn your_own_pr_cannot_be_approved() {
        // GitHub contesta 422 si apruebas tu propio PR: «Aprobar» se apaga y dice por qué, y su clic no manda nada.
        let (base, pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let mut tuyo = pr(318);
        tuyo.author = "ana".into();
        tuyo.detalle = Some(github::Detalle {
            sha: "aaa318".into(),
            ..github::Detalle::default()
        });
        d.guardados.insert(
            "o/r".into(),
            Guardado {
                prs: Some((Leido::ahora(), vec![tuyo], 1)),
                ..Guardado::default()
            },
        );
        let t = token();
        d.abrir(Pestana::Prs);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.detail.buttons[1].off.as_deref(), Some("Es tuyo"));
        d.lang = "en";
        d.enviada = None;
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.detail.buttons[1].off.as_deref(), Some("It's yours"));
        d.clic("aprobar:318:aaa318", Some((&t, "ana")));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(
            !rutas_de(&pedidos).iter().any(|r| r.ends_with("/reviews")),
            "nada va a GitHub"
        );
        // El de otro sí se aprueba.
        let s = split(d.hoja(Some("beto"), Instant::now(), SystemTime::now()));
        assert_eq!(s.detail.buttons[1].off, None);
    }

    #[test]
    fn approving_marks_the_row_at_once() {
        let (base, _pedidos) = servidor_rutas(|ruta| {
            if ruta == "/repos/o/r/pulls/318/reviews" {
                ("HTTP/1.1 200 OK".into(), r#"{"state":"APPROVED"}"#.into())
            } else {
                github(ruta)
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        assert_eq!(d.guardados["o/r"].aprobados, Some(HashSet::new()));
        d.clic("aprobar:318:aaa318", Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        // Sin esperar la búsqueda del siguiente minuto.
        assert_eq!(d.guardados["o/r"].aprobados, Some(HashSet::from([318])));
    }

    /// Un GitHub falso donde el PR 309, que no es el elegido, también tiene su rama, su +/−, su CI y lo de su detalle.
    fn con_el_309(ruta: &str) -> (String, String) {
        let ok = |etag: &str, cuerpo: &str| {
            (
                format!("HTTP/1.1 200 OK\r\netag: \"{etag}\""),
                cuerpo.to_string(),
            )
        };
        if ruta == "/repos/o/r/pulls/309" {
            ok(
                "p309",
                r#"{"number":309,"title":"Webhooks de entrega con reintento","user":{"login":"leo"},"body":null,
                "head":{"ref":"fix/webhooks","sha":"ccc309","repo":{"full_name":"o/r"}},
                "base":{"ref":"main","repo":{"full_name":"o/r"}},"additions":12,"deletions":3,
                "requested_reviewers":[],"commits":2,"mergeable_state":"clean"}"#,
            )
        } else if ruta.starts_with("/repos/o/r/commits/ccc309/check-runs") {
            ok(
                "c309",
                r#"{"check_runs":[{"name":"tests","status":"completed","conclusion":"success"}]}"#,
            )
        } else if ruta.starts_with("/repos/o/r/pulls/309/") {
            ok("v309", "[]")
        } else {
            github(ruta)
        }
    }

    /// Las rutas pedidas, sin el método.
    fn rutas_de(pedidos: &Receiver<String>) -> Vec<String> {
        pedidos
            .try_iter()
            .map(|p| p.split(' ').nth(1).unwrap().to_string())
            .collect()
    }

    #[test]
    fn each_row_gets_its_ci_and_changes() {
        let (base, pedidos) = servidor_rutas(con_el_309);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        // El 309 no es el elegido y su renglón ya dice su CI y su +/−.
        let item = &s.list.items[1];
        assert_eq!(item.number, "#309");
        assert!(!item.selected);
        assert_eq!(item.badge, Some(("CI pasa".into(), Tone::Dim)));
        assert!(item.meta.ends_with(" · +12 −3"), "{}", item.meta);
        // Para su renglón bastan su PR y los checks de su cabeza: sus revisiones y sus archivos son del detalle.
        let rutas = rutas_de(&pedidos);
        assert!(rutas.contains(&"/repos/o/r/pulls/309".into()), "{rutas:?}");
        assert!(
            rutas
                .iter()
                .any(|r| r.starts_with("/repos/o/r/commits/ccc309/check-runs")),
            "{rutas:?}"
        );
        assert!(
            !rutas.iter().any(|r| r.starts_with("/repos/o/r/pulls/309/")),
            "{rutas:?}"
        );
        // Lo del renglón no basta para fusionar: sin sus revisiones, un «Fusionar ahora» no manda nada.
        assert!(
            d.clic("ahora:309:ccc309:main", Some((&t, "ana")))
                .is_empty()
        );
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(!rutas_de(&pedidos).iter().any(|r| r.ends_with("/merge")));
        // Al elegirlo, «Fusionar» espera sus revisiones, que se piden ya.
        assert!(d.clic("pr:309", Some((&t, "ana"))).is_empty());
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let fusionar = |s: &Split| s.detail.buttons[2].off.clone();
        assert_eq!(fusionar(&s), Some("Leyendo GitHub…".into()));
        aplicar_todo(&mut d, &rx);
        let rutas = rutas_de(&pedidos);
        assert!(
            rutas.contains(&"/repos/o/r/pulls/309/reviews?per_page=50".into()),
            "{rutas:?}"
        );
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(fusionar(&s), None);
    }

    #[test]
    fn rows_are_asked_once_a_minute_with_their_etags() {
        let (base, pedidos) = servidor_rutas(con_el_309);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        pedidos.try_iter().count();
        // Un ciclo antes del minuto: la lista y el elegido, nada del renglón del 309.
        assert_eq!(d.aplicar(Llegada::Tic, Some((&t, "ana"))), None);
        aplicar_todo(&mut d, &rx);
        let rutas = rutas_de(&pedidos);
        assert!(
            rutas.iter().any(|r| r.starts_with("/search/issues")),
            "{rutas:?}"
        );
        assert!(rutas.contains(&"/repos/o/r/pulls/318".into()), "{rutas:?}");
        assert!(!rutas.iter().any(|r| r.contains("309")), "{rutas:?}");
        // Pasado el minuto, el renglón se vuelve a pedir, con el `ETag` de cada parte: un 304 no gasta cuota.
        for p in &mut d.guardados.get_mut("o/r").unwrap().prs.as_mut().unwrap().1 {
            p.pedido = p.pedido.map(|t| t.checked_sub(RENGLON).unwrap());
        }
        assert_eq!(d.aplicar(Llegada::Tic, Some((&t, "ana"))), None);
        aplicar_todo(&mut d, &rx);
        let todos: Vec<String> = pedidos.try_iter().collect();
        let pedido = |inicio: &str| {
            todos
                .iter()
                .find(|p| p.starts_with(inicio))
                .unwrap_or_else(|| panic!("falta {inicio}: {todos:?}"))
                .clone()
        };
        let pull = pedido("get /repos/o/r/pulls/309 ");
        assert!(pull.contains("if-none-match: \"p309\"\r\n"), "{pull}");
        let checks = pedido("get /repos/o/r/commits/ccc309/check-runs");
        assert!(checks.contains("if-none-match: \"c309\"\r\n"), "{checks}");
    }

    /// Atrasa un minuto el último pedido del PR `n`: su renglón vuelve a tocar.
    fn atrasar(d: &mut Datos, n: u32) {
        let prs = &mut d.guardados.get_mut("o/r").unwrap().prs.as_mut().unwrap().1;
        let p = prs.iter_mut().find(|p| p.number == n).unwrap();
        p.pedido = p.pedido.map(|t| t.checked_sub(RENGLON).unwrap());
    }

    #[test]
    fn a_filter_change_keeps_each_row_and_its_etags() {
        let (base, pedidos) = servidor_rutas(con_el_309);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        // A «Todos» (318 y 316) y de vuelta, antes del minuto: el 309 vuelve con lo suyo y no se pide.
        d.clic("f:prs", Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        pedidos.try_iter().count();
        d.clic("f:revision", Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let rutas = rutas_de(&pedidos);
        assert!(!rutas.iter().any(|r| r.contains("309")), "{rutas:?}");
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        assert_eq!(s.list.items[1].badge, Some(("CI pasa".into(), Tone::Dim)));
        assert!(s.list.items[1].meta.ends_with(" · +12 −3"));
        // Pasado el minuto, se pide con su `ETag`.
        atrasar(&mut d, 309);
        d.aplicar(Llegada::Tic, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let pull = pedidos
            .try_iter()
            .find(|p| p.starts_with("get /repos/o/r/pulls/309 "))
            .expect("el renglón del 309");
        assert!(pull.contains("if-none-match: \"p309\"\r\n"), "{pull}");
    }

    #[test]
    fn a_row_of_another_pr_does_not_ask_the_chosen_detail() {
        let (base, pedidos) = servidor_rutas(con_el_309);
        let (mut d, _rx) = datos(&base);
        // El 318, elegido, sin sus revisiones todavía; el 309, otro renglón.
        let mut elegido = pr(318);
        elegido.detalle = Some(github::Detalle::default());
        d.guardados.insert(
            "o/r".into(),
            Guardado {
                prs: Some((Leido::ahora(), vec![elegido, pr(309)], 2)),
                ..Guardado::default()
            },
        );
        let t = token();
        d.abrir(Pestana::Prs);
        let renglon = Llegada::Detalle {
            vuelta: d.vuelta,
            repo: "o/r".into(),
            n: 309,
            todo: false,
            partes: Vec::new(),
            guard: d.encurso.tomar("o/r#309").unwrap(),
        };
        d.aplicar(renglon, Some((&t, "ana")));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(rutas_de(&pedidos), Vec::<String>::new());
    }

    #[test]
    fn a_new_head_waits_for_its_reviews_before_merging() {
        let movida = Arc::new(AtomicBool::new(false));
        let cabeza = movida.clone();
        let (base, _pedidos) = servidor_rutas(move |ruta| {
            if ruta == "/repos/o/r/pulls/318" && cabeza.load(Ordering::SeqCst) {
                let pull = fixture("pull-318").replace("aaa318", "ccc318");
                ("HTTP/1.1 200 OK".into(), pull)
            } else if ruta.contains("/check-runs") && ruta.contains("318") {
                (
                    "HTTP/1.1 200 OK".into(),
                    r#"{"check_runs":[{"name":"tests","status":"completed","conclusion":"success"}]}"#
                        .into(),
                )
            } else {
                con_el_309(ruta)
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        let fusionar = |d: &mut Datos| {
            d.abrir(Pestana::Prs);
            let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
            s.detail.buttons[2].clone()
        };
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        assert_eq!(fusionar(&mut d).off, None);
        // Se elige el 309; el 318 queda como renglón y alguien empuja a su rama.
        d.clic("pr:309", Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        movida.store(true, Ordering::SeqCst);
        atrasar(&mut d, 318);
        d.aplicar(Llegada::Tic, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        // Con la cabeza nueva, las revisiones que se leyeron eran de la anterior: «Fusionar» espera las suyas.
        d.clic("pr:318", Some((&t, "ana")));
        let boton = fusionar(&mut d);
        assert_eq!(boton.off, Some("Leyendo GitHub…".into()));
        assert!(boton.menu.is_empty());
        aplicar_todo(&mut d, &rx);
        let boton = fusionar(&mut d);
        assert_eq!(boton.off, None);
        assert_eq!(boton.menu.last().unwrap().button, "ahora:318:ccc318:main");
    }

    #[test]
    fn approved_rows_come_from_one_search_a_minute() {
        // La lista: 318 (el elegido), 309 y 305, los dos con CI que pasa. La búsqueda de aprobados da el 309 y, más
        // tarde, ninguno.
        let ninguno = Arc::new(AtomicBool::new(false));
        let ya_no = ninguno.clone();
        let (base, pedidos) = servidor_rutas(move |ruta| {
            let ok = |etag: &str, cuerpo: String| {
                (format!("HTTP/1.1 200 OK\r\netag: \"{etag}\""), cuerpo)
            };
            if ruta.contains("review:approved") {
                if ya_no.load(Ordering::SeqCst) {
                    ok("a0", r#"{"total_count":0,"items":[]}"#.into())
                } else {
                    ok("a1", r#"{"total_count":1,"items":[{"number":309}]}"#.into())
                }
            } else if ruta.starts_with("/search/issues") {
                let mut lista = json("search-prs");
                let mut otro = lista["items"][1].clone();
                otro["number"] = 305.into();
                lista["items"].as_array_mut().unwrap().push(otro);
                ok("s", lista.to_string())
            } else if ruta == "/repos/o/r/pulls/305" {
                let pull = con_el_309("/repos/o/r/pulls/309").1;
                ok("p305", pull.replace("309", "305"))
            } else {
                con_el_309(&ruta.replace("305", "309"))
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        let marcas = |d: &mut Datos| {
            d.abrir(Pestana::Prs);
            let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
            s.list
                .items
                .iter()
                .map(|i| (i.number.clone(), i.badge.clone().map(|b| b.0)))
                .collect::<Vec<_>>()
        };
        let marca = |n: &str, b: Option<&str>| (n.to_string(), b.map(String::from));
        // El 309 está en la búsqueda; el 305 no. El 318, elegido, va por sus revisiones (y su CI falla).
        assert_eq!(
            marcas(&mut d),
            [
                marca("#318", Some("CI falla")),
                marca("#309", Some("aprobado")),
                marca("#305", Some("CI pasa"))
            ]
        );
        let busquedas = |rutas: &[String]| {
            rutas
                .iter()
                .filter(|r| r.contains("review:approved"))
                .count()
        };
        assert_eq!(busquedas(&rutas_de(&pedidos)), 1);
        // Un ciclo antes del minuto no la repite.
        d.aplicar(Llegada::Tic, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        assert_eq!(busquedas(&rutas_de(&pedidos)), 0);
        // Pasado el minuto va con su `ETag`; el 309 ya no sale y pierde la marca.
        ninguno.store(true, Ordering::SeqCst);
        let g = d.guardados.get_mut("o/r").unwrap();
        g.aprobados_pedido = g.aprobados_pedido.map(|t| t.checked_sub(RENGLON).unwrap());
        d.aplicar(Llegada::Tic, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let busqueda = pedidos
            .try_iter()
            .find(|p| p.contains("review:approved"))
            .expect("la búsqueda de aprobados");
        assert!(busqueda.contains("if-none-match: \"a1\"\r\n"), "{busqueda}");
        assert_eq!(marcas(&mut d)[1], marca("#309", Some("CI pasa")));
    }

    #[test]
    fn approved_search_asks_nothing_under_the_limit_closed_or_unlinked() {
        let (base, pedidos) = servidor_rutas(github);
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        for (cred, limite, abierta) in [
            (Some((&t, "ana")), true, true),
            (Some((&t, "ana")), false, false),
            (None, false, true),
        ] {
            d.limite = limite.then(|| SystemTime::now() + Duration::from_secs(3600));
            if abierta {
                d.abrir(Pestana::Prs);
            } else {
                d.cerrar();
            }
            d.pedir_aprobados(cred);
        }
        thread::sleep(Duration::from_millis(300));
        assert_eq!(rx.try_iter().count(), 0);
        assert_eq!(rutas_de(&pedidos), Vec::<String>::new());
        // Con todo en orden sí sale, una vez aunque se pida dos (la llave), y lo de otra cuenta se descarta.
        d.limite = None;
        d.abrir(Pestana::Prs);
        d.pedir_aprobados(Some((&t, "ana")));
        d.guardados.get_mut("o/r").unwrap().aprobados_pedido = None;
        d.pedir_aprobados(Some((&t, "ana")));
        let llegada = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(llegada, Llegada::Aprobados { .. }));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(rx.try_iter().count(), 0);
        d.olvidar();
        d.aplicar(llegada, Some((&t, "ana")));
        assert!(d.guardados.get("o/r").is_none_or(|g| g.aprobados.is_none()));
    }

    #[test]
    fn a_304_on_the_reviews_of_a_new_head_keeps_merge_on() {
        let movida = Arc::new(AtomicBool::new(false));
        let cabeza = movida.clone();
        let (base, pedidos) = servidor_rutas(move |ruta| {
            let nueva = cabeza.load(Ordering::SeqCst);
            if ruta == "/repos/o/r/pulls/318" && nueva {
                let pull = fixture("pull-318").replace("aaa318", "ccc318");
                ("HTTP/1.1 200 OK".into(), pull)
            } else if ruta.starts_with("/repos/o/r/pulls/318/reviews") && nueva {
                ("HTTP/1.1 304 Not Modified".into(), String::new())
            } else if ruta.contains("/check-runs") && ruta.contains("318") {
                (
                    "HTTP/1.1 200 OK".into(),
                    r#"{"check_runs":[{"name":"tests","status":"completed","conclusion":"success"}]}"#
                        .into(),
                )
            } else {
                con_el_309(ruta)
            }
        });
        let (mut d, rx) = datos(&base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(Some((&t, "ana")), false);
        aplicar_todo(&mut d, &rx);
        pedidos.try_iter().count();
        // Alguien empuja al 318, el elegido: un solo sondeo trae la cabeza nueva y sus revisiones siguen (304).
        movida.store(true, Ordering::SeqCst);
        d.aplicar(Llegada::Tic, Some((&t, "ana")));
        aplicar_todo(&mut d, &rx);
        let revisiones: Vec<String> = pedidos
            .try_iter()
            .filter(|p| p.starts_with("get /repos/o/r/pulls/318/reviews"))
            .collect();
        assert_eq!(revisiones.len(), 1, "{revisiones:?}");
        assert!(revisiones[0].contains("if-none-match: \"reviews\"\r\n"));
        d.abrir(Pestana::Prs);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let fusionar = &s.detail.buttons[2];
        assert_eq!(fusionar.off, None);
        assert_eq!(
            fusionar.menu.last().unwrap().button,
            "ahora:318:ccc318:main"
        );
    }

    #[test]
    fn a_row_answer_after_a_filter_change_is_kept() {
        let (base, _pedidos) = servidor_rutas(github);
        let (mut d, _rx) = datos(&base);
        d.guardados.insert(
            "o/r".into(),
            Guardado {
                vistos: HashMap::from([(309, pr(309))]),
                ..Guardado::default()
            },
        );
        let ruta = "/repos/o/r/pulls/309".to_string();
        let pull = serde_json::from_str(&con_el_309(&ruta).1).unwrap();
        let renglon = Llegada::Detalle {
            vuelta: d.vuelta,
            repo: "o/r".into(),
            n: 309,
            todo: false,
            partes: vec![(
                Parte::Pull,
                ruta.clone(),
                Resp::Fresh {
                    body: pull,
                    etag: Some("\"p309\"".into()),
                    total: None,
                },
            )],
            guard: d.encurso.tomar("o/r#309").unwrap(),
        };
        let t = token();
        d.aplicar(renglon, Some((&t, "ana")));
        let g = &d.guardados["o/r"];
        assert_eq!((g.vistos[&309].added, g.vistos[&309].removed), (12, 3));
        assert_eq!(g.etags.get(&ruta).map(String::as_str), Some("\"p309\""));
    }

    #[test]
    fn rows_ask_nothing_under_the_limit_closed_or_unlinked() {
        let (base, pedidos) = servidor_rutas(con_el_309);
        let (mut d, rx) = datos(&base);
        d.guardados.insert(
            "o/r".into(),
            Guardado {
                prs: Some((Leido::ahora(), vec![pr(318), pr(309)], 2)),
                ..Guardado::default()
            },
        );
        let t = token();
        d.abrir(Pestana::Prs);
        // La lista vuelve con un 304: es cuando se piden los renglones que tocan.
        let llega = |d: &mut Datos, cred: Option<(&Secret, &str)>| {
            let ruta = Filtro::Revision.ruta(&repo(), "ana");
            let guard = d.encurso.tomar(&ruta).unwrap();
            let lista = Llegada::Lista {
                vuelta: d.vuelta,
                repo: "o/r".into(),
                pestana: Pestana::Prs,
                ruta,
                resp: Resp::Same,
                guard,
            };
            d.aplicar(lista, cred);
            d.aplicar(Llegada::Tic, cred);
            thread::sleep(Duration::from_millis(300));
            (rx.try_iter().count(), pedidos.try_iter().count())
        };
        d.limite = Some(SystemTime::now() + Duration::from_secs(3600));
        assert_eq!(llega(&mut d, Some((&t, "ana"))), (0, 0));
        d.limite = None;
        d.cerrar();
        assert_eq!(llega(&mut d, Some((&t, "ana"))), (0, 0));
        d.abrir(Pestana::Prs);
        assert_eq!(llega(&mut d, None), (0, 0));
        // Con todo en orden, la misma llegada sí pide: la prueba no pasa por no pedir nunca.
        let (llegadas, hechos) = llega(&mut d, Some((&t, "ana")));
        assert!(llegadas > 0 && hechos > 0, "{llegadas} {hechos}");
    }

    #[test]
    fn a_project_off_github_says_so() {
        let (mut d, _rx) = datos("http://127.0.0.1:9");
        d.poner_repo(None);
        d.abrir(Pestana::Prs);
        let Some(FromPlugin::Layer { sheet, .. }) =
            d.hoja(Some("ana"), Instant::now(), SystemTime::now())
        else {
            panic!("se esperaba la capa");
        };
        assert_eq!(sheet.title, "Este proyecto no está en GitHub");
        assert!(sheet.split.is_none());
        // Cerrada, nada.
        d.cerrar();
        assert_eq!(d.hoja(Some("ana"), Instant::now(), SystemTime::now()), None);
    }

    /// Un GitHub falso para el fondo: el #318 espera tu revisión, el #321 (feat/vendedores, de `o/r`) está abierto y
    /// su cabeza tiene la CI que falla en lint; cada ruta con su `ETag`, y un 304 si el pedido lo trae.
    pub(crate) fn github_del_fondo(ruta: &str) -> (String, String) {
        let cuerpo = if ruta.starts_with("/search/issues") {
            r#"{"total_count":1,"items":[{"number":318,"title":"Recibos por vendedor"}]}"#
        } else if ruta.starts_with("/repos/o/r/pulls?") {
            r#"[{"number":321,"head":{"ref":"feat/vendedores","sha":"c321","repo":{"full_name":"o/r"}},"base":{"ref":"main"}}]"#
        } else if ruta.starts_with("/repos/o/r/commits/c321/check-runs") {
            r#"{"check_runs":[{"name":"lint","status":"completed","conclusion":"failure"}]}"#
        } else if ruta.starts_with("/repos/o/r/issues?") {
            "[]"
        } else {
            return (
                "HTTP/1.1 404 Not Found".into(),
                r#"{"message":"Not Found"}"#.into(),
            );
        };
        ("HTTP/1.1 200 OK\r\netag: \"e\"".into(), cuerpo.into())
    }
}
