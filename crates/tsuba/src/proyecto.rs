//! Qué es un proyecto: el checkout principal del repositorio git donde está una carpeta. Un worktree es del proyecto
//! de su checkout principal; un submódulo es su propio proyecto; fuera de git, «Sueltas».
//!
//! `ubicar` y `origin` leen archivos de git (sin procesos); `worktrees` y `crear_worktree` corren `git`. Todo esto va
//! fuera del hilo de la interfaz.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde::{Deserialize, Serialize};

use crate::git;

/// El nombre de «Sueltas», y lo que se ve como su nombre.
pub const SUELTAS: &str = "Sueltas";
/// Lo más que se lee del `config` de un repositorio: el `origin` suele estar al principio.
const MAX_CONFIG: u64 = 64 * 1024;

/// El proyecto de una pestaña.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProyectoId {
    /// La ruta absoluta y canónica del checkout principal.
    Repo(PathBuf),
    /// Las pestañas fuera de un repositorio.
    Sueltas,
}

/// Dónde cae una carpeta: su proyecto y, si está en un worktree que no es el checkout principal, la carpeta del
/// worktree y su rama.
#[derive(Clone, Debug, PartialEq)]
pub struct Ubicacion {
    pub proyecto: ProyectoId,
    pub worktree: Option<(PathBuf, String)>,
}

/// El proyecto de `dir`: sube hasta el primer `.git`. Si es carpeta, esa raíz es el checkout principal. Si es un
/// archivo cuyo `gitdir` tiene `commondir`, es un worktree, del proyecto de su carpeta común (`proyecto_de_comun`), y
/// la rama sale del HEAD de ese `gitdir` (vacía si no se puede leer). Sin `commondir` (un submódulo), o con un `.git`
/// archivo que no se entiende, la raíz es su propio proyecto. Sin `.git`, o con una ruta relativa, «Sueltas». Las
/// rutas son las canónicas. Lee archivos: nunca en el hilo de la interfaz. Solo lo usan las pruebas: la app ubica
/// con `ubicar_con_origin`.
#[cfg(test)]
pub fn ubicar(dir: &Path) -> Ubicacion {
    ubicar_con_comun(dir).0
}

/// `ubicar` y el `origin` de su proyecto, en un solo paso fuera del hilo de la interfaz: se lee del `config` de la
/// carpeta común que encontró `ubicar`, sin volver a buscarla. «Sueltas» no tiene `origin`.
pub fn ubicar_con_origin(dir: &Path) -> (Ubicacion, Option<String>) {
    let (ubicacion, comun) = ubicar_con_comun(dir);
    (ubicacion, comun.as_deref().and_then(origin_de_comun))
}

/// `ubicar`, y la carpeta de git cuyo `config` vale para el proyecto (la común, en un worktree), si se encontró.
fn ubicar_con_comun(dir: &Path) -> (Ubicacion, Option<PathBuf>) {
    let sueltas = Ubicacion {
        proyecto: ProyectoId::Sueltas,
        worktree: None,
    };
    if !dir.is_absolute() {
        return (sueltas, None);
    }
    // Una carpeta que ya no existe no se puede canonicalizar: se busca su `.git` igual.
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let Some(git) = git::find_git(&dir) else {
        return (sueltas, None);
    };
    let Some(root) = git.parent().map(Path::to_path_buf) else {
        return (sueltas, None);
    };
    if git.is_dir() {
        let solo = Ubicacion {
            proyecto: ProyectoId::Repo(root),
            worktree: None,
        };
        return (solo, Some(git));
    }
    let gitdir = git::gitdir(&git);
    if let Some(gitdir) = &gitdir
        && let Some(comun) = carpeta_comun(gitdir)
    {
        let rama = git::read_small(&gitdir.join("HEAD"))
            .and_then(|head| git::parse_head(&head))
            .unwrap_or_default();
        let worktree = Ubicacion {
            proyecto: ProyectoId::Repo(proyecto_de_comun(&comun)),
            worktree: Some((root, rama)),
        };
        return (worktree, Some(comun));
    }
    let solo = Ubicacion {
        proyecto: ProyectoId::Repo(root),
        worktree: None,
    };
    (solo, gitdir)
}

/// El proyecto de un worktree según su carpeta común: si se llama `.git`, el checkout que la contiene; si no (un
/// repositorio `bare` con worktrees, o el worktree de un submódulo), la carpeta común misma (Ruling R7).
fn proyecto_de_comun(comun: &Path) -> PathBuf {
    match comun.parent() {
        Some(principal) if comun.file_name() == Some(OsStr::new(".git")) => principal.to_path_buf(),
        _ => comun.to_path_buf(),
    }
}

/// «dueño/repo» si el `url` de `[remote "origin"]` del proyecto `root` (la ruta de un `ProyectoId::Repo`: un checkout
/// o un repositorio `bare`) es de github.com (`git@github.com:dueño/repo`, `https://github.com/dueño/repo` o
/// `ssh://git@github.com/dueño/repo`, con `.git` o sin él). Se lee el `config` común, así que desde un worktree da lo
/// mismo que desde el checkout principal. No sube a buscar un `.git` más arriba: sería el de otro repositorio. Otro
/// host, sin `origin` o lo que no se pueda leer: `None`. Lee archivos: nunca en el hilo de la interfaz. Solo lo usan
/// las pruebas: la app lo lee con `ubicar_con_origin`.
#[cfg(test)]
pub fn origin(root: &Path) -> Option<String> {
    if !root.is_absolute() {
        return None;
    }
    let git = root.join(".git");
    let comun = if git.is_dir() {
        git
    } else if git.symlink_metadata().is_ok() {
        let gitdir = git::gitdir(&git)?;
        carpeta_comun(&gitdir).unwrap_or(gitdir)
    } else if root.join("HEAD").is_file() && root.join("config").is_file() {
        // Un repositorio `bare`: la carpeta es la de git.
        root.to_path_buf()
    } else {
        return None;
    };
    origin_de_comun(&comun)
}

/// El `origin` de github.com que dice el `config` de una carpeta de git.
fn origin_de_comun(comun: &Path) -> Option<String> {
    let config = git::read_upto(&comun.join("config"), MAX_CONFIG)?;
    de_github(url_de_origin(&config)?)
}

/// La carpeta común de git de un worktree, según su `commondir`. `None` si no lo tiene: un submódulo.
fn carpeta_comun(gitdir: &Path) -> Option<PathBuf> {
    let text = git::read_small(&gitdir.join("commondir"))?;
    let rel = text.lines().next()?.trim();
    if rel.is_empty() {
        return None;
    }
    gitdir.join(rel).canonicalize().ok()
}

/// El primer `url` de la sección `[remote "origin"]` de un `config` de git.
fn url_de_origin(config: &str) -> Option<&str> {
    let mut en_origin = false;
    for line in config.lines().map(str::trim) {
        if let Some(seccion) = line.strip_prefix('[') {
            let seccion = seccion.split(']').next().unwrap_or_default();
            let mut partes = seccion.split_whitespace();
            en_origin = partes
                .next()
                .is_some_and(|nombre| nombre.eq_ignore_ascii_case("remote"))
                && partes.next() == Some("\"origin\"")
                && partes.next().is_none();
        } else if en_origin
            && let Some((clave, valor)) = line.split_once('=')
            && clave.trim().eq_ignore_ascii_case("url")
        {
            return Some(valor.trim().trim_matches('"'));
        }
    }
    None
}

/// «dueño/repo» de una dirección de github.com; cualquier otra cosa, `None`.
fn de_github(url: &str) -> Option<String> {
    let ruta = url
        .strip_prefix("git@github.com:")
        .or_else(|| url.strip_prefix("https://github.com/"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let ruta = ruta.strip_suffix(".git").unwrap_or(ruta);
    let (dueno, repo) = ruta.split_once('/')?;
    let valido = |parte: &str| {
        !parte.is_empty() && !parte.contains('/') && !parte.chars().any(char::is_control)
    };
    (valido(dueno) && valido(repo)).then(|| format!("{dueno}/{repo}"))
}

/// El nombre de un proyecto que nadie ha nombrado: su `origin`, o si no tiene, el nombre de la carpeta del checkout
/// principal. «Sueltas» se llama así.
pub fn nombre_por_omision(id: &ProyectoId, origin: Option<&str>) -> String {
    match (id, origin) {
        (ProyectoId::Sueltas, _) => SUELTAS.to_owned(),
        (ProyectoId::Repo(_), Some(origin)) => origin.to_owned(),
        (ProyectoId::Repo(root), None) => root.file_name().map_or_else(
            || root.display().to_string(),
            |nombre| nombre.to_string_lossy().into_owned(),
        ),
    }
}

/// Un worktree del proyecto, como lo lista git.
#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub dir: PathBuf,
    /// `None` con HEAD suelto o en un repositorio sin checkout (`bare`).
    pub rama: Option<String>,
    /// El checkout principal: el primero que lista git.
    pub principal: bool,
}

/// Los worktrees del repositorio de `root`, el checkout principal primero (`git -C root worktree list --porcelain`).
/// Uno `bare`, con HEAD suelto o cuya carpeta ya no existe (`prunable`) se lista con lo que dé git. Si git falla, el
/// error lleva su stderr en una línea. Corre un proceso: nunca en el hilo de la interfaz.
pub fn worktrees(root: &Path) -> io::Result<Vec<Worktree>> {
    let out = git_en(root)
        .args(["worktree", "list", "--porcelain"])
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(una_linea(&out)));
    }
    Ok(leer_lista(&String::from_utf8_lossy(&out.stdout)))
}

/// La lista de `git worktree list --porcelain`: bloques separados por una línea vacía, cada uno con `worktree <ruta>`
/// y, si tiene rama, `branch refs/heads/<rama>`.
fn leer_lista(text: &str) -> Vec<Worktree> {
    let mut lista: Vec<Worktree> = Vec::new();
    for bloque in text.split("\n\n") {
        let mut dir = None;
        let mut rama = None;
        for line in bloque.lines() {
            if let Some(ruta) = line.strip_prefix("worktree ") {
                dir = Some(PathBuf::from(ruta));
            } else if let Some(referencia) = line.strip_prefix("branch ") {
                let nombre = referencia.strip_prefix("refs/heads/").unwrap_or(referencia);
                rama = Some(nombre.to_owned());
            }
        }
        if let Some(dir) = dir {
            // Una carpeta que ya no existe se queda como la dio git.
            let dir = dir.canonicalize().unwrap_or(dir);
            let principal = lista.is_empty();
            lista.push(Worktree {
                dir,
                rama,
                principal,
            });
        }
    }
    lista
}

/// Dónde va el worktree de `rama`: junto al checkout principal, `<padre>/<carpeta>-<rama>`, con lo que no sea
/// `[A-Za-z0-9._-]` en la rama (las `/` también) cambiado por `-`.
pub fn carpeta_nueva(root: &Path, rama: &str) -> PathBuf {
    let saneada: String = rama
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let carpeta = root
        .file_name()
        .map(|nombre| nombre.to_string_lossy().into_owned())
        .unwrap_or_default();
    root.parent()
        .unwrap_or(root)
        .join(format!("{carpeta}-{saneada}"))
}

/// Crea el worktree de `rama` en `carpeta_nueva(root, rama)` y da su carpeta: `git worktree add -- <carpeta> <rama>`
/// si la rama existe, `git worktree add -b <rama> -- <carpeta>` si no. Antes, `rama` tiene que ser un nombre de rama
/// válido tal cual (`git check-ref-format --branch`): uno que empiece con `-` llegaría como opción al `git branch`
/// que corre `worktree add -b`. Un error da el stderr de git en una línea. Corre procesos: nunca en el hilo de la
/// interfaz.
pub fn crear_worktree(root: &Path, rama: &str) -> Result<PathBuf, String> {
    let invalida = || format!("«{rama}» no es un nombre de rama válido");
    if rama.is_empty() || rama.starts_with('-') {
        return Err(invalida());
    }
    let formato = git_en(root)
        .args(["check-ref-format", "--branch", rama])
        .output()
        .map_err(|err| err.to_string())?;
    // `--branch` también expande `@{-1}` y compañía: solo vale el nombre que vuelve igual.
    if !formato.status.success() || String::from_utf8_lossy(&formato.stdout).trim_end() != rama {
        return Err(invalida());
    }
    let carpeta = carpeta_nueva(root, rama);
    let existe = git_en(root)
        .args(["show-ref", "--verify", "--quiet"])
        .arg(format!("refs/heads/{rama}"))
        .status()
        .map_err(|err| err.to_string())?
        .success();
    let mut add = git_en(root);
    add.args(["worktree", "add"]);
    if existe {
        add.arg("--").arg(&carpeta).arg(rama);
    } else {
        add.args(["-b", rama, "--"]).arg(&carpeta);
    }
    let out = add.output().map_err(|err| err.to_string())?;
    if !out.status.success() {
        return Err(una_linea(&out));
    }
    Ok(carpeta.canonicalize().unwrap_or(carpeta))
}

/// `git -C <root>`, sin entrada y sin salida heredadas. Sin el `GIT_DIR`, `GIT_WORK_TREE` ni `GIT_INDEX_FILE` del
/// shell que abrió Tsuba: con ellos, git miraría otro repositorio que `root`.
pub(crate) fn git_en(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    git
}

/// El stderr de git en una línea; si no dijo nada, cómo terminó.
fn una_linea(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let linea = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if linea.is_empty() {
        format!("git terminó con {}", out.status)
    } else {
        linea
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Una carpeta temporal que se borra al soltarla, con el pid y un contador: las pruebas corren en paralelo.
    /// `raw` es la ruta tal como la da el sistema (en la Mac, /var/… es un enlace a /private/var/…); `real`, la
    /// canónica, que es la que dan las funciones.
    pub(crate) struct TempDir {
        raw: PathBuf,
        real: PathBuf,
    }

    impl TempDir {
        pub(crate) fn new() -> TempDir {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let raw = std::env::temp_dir().join(format!("tsuba-proy-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&raw);
            fs::create_dir_all(&raw).expect("carpeta temporal");
            let real = raw.canonicalize().expect("ruta real");
            TempDir { raw, real }
        }

        pub(crate) fn dir(&self, rel: &str) -> PathBuf {
            let path = self.real.join(rel);
            fs::create_dir_all(&path).expect("carpetas");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.real);
        }
    }

    /// Corre git en `dir` sin la configuración del usuario ni la del sistema, y exige que salga bien.
    pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Un repositorio de verdad en `<tmp>/<name>`, en la rama `main`, con un commit.
    pub(crate) fn repo(tmp: &TempDir, name: &str) -> PathBuf {
        let root = tmp.dir(name);
        git(&root, &["-c", "init.defaultBranch=main", "init", "-q"]);
        git(&root, &["config", "user.name", "Prueba"]);
        git(&root, &["config", "user.email", "prueba@example.com"]);
        git(&root, &["config", "commit.gpgsign", "false"]);
        fs::write(root.join("LEEME"), "hola\n").expect("escribir");
        git(&root, &["add", "LEEME"]);
        git(&root, &["commit", "-q", "-m", "inicio"]);
        root
    }

    #[test]
    fn a_plain_repo_is_its_own_project() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        tmp.dir("repo/src/deep");
        let solo = Ubicacion {
            proyecto: ProyectoId::Repo(root.clone()),
            worktree: None,
        };
        assert_eq!(ubicar(&root), solo);
        assert_eq!(ubicar(&root.join("src/deep")), solo);
        // Por una ruta que no es la canónica también: el id es siempre la ruta real.
        assert_eq!(ubicar(&tmp.raw.join("repo/src")), solo);
    }

    #[test]
    fn a_worktree_belongs_to_its_main_checkout() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let wt = tmp.real.join("wt");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "v1/pie",
                wt.to_str().unwrap(),
            ],
        );
        let sub = tmp.dir("wt/crates");
        let esperada = Ubicacion {
            proyecto: ProyectoId::Repo(root.clone()),
            worktree: Some((wt.clone(), "v1/pie".into())),
        };
        assert_eq!(ubicar(&wt), esperada);
        assert_eq!(ubicar(&sub), esperada);
        assert_eq!(ubicar(&tmp.raw.join("wt/crates")), esperada);
        // El checkout principal no es un worktree.
        assert_eq!(ubicar(&root).worktree, None);

        // Con HEAD suelto, la rama es el sha corto.
        let suelto = tmp.real.join("suelto");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                suelto.to_str().unwrap(),
            ],
        );
        let sha = git(&root, &["rev-parse", "--short=7", "HEAD"]);
        assert_eq!(
            ubicar(&suelto),
            Ubicacion {
                proyecto: ProyectoId::Repo(root.clone()),
                worktree: Some((suelto, sha)),
            }
        );
    }

    #[test]
    fn a_submodule_is_its_own_project() {
        let tmp = TempDir::new();
        let lib = repo(&tmp, "lib");
        let root = repo(&tmp, "repo");
        git(
            &root,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                lib.to_str().unwrap(),
                "sub",
            ],
        );
        let sub = root.join("sub");
        assert!(
            sub.join(".git").is_file(),
            "el submódulo tiene un `.git` archivo"
        );
        assert_eq!(
            ubicar(&sub),
            Ubicacion {
                proyecto: ProyectoId::Repo(sub.clone()),
                worktree: None,
            }
        );
    }

    #[test]
    fn a_bare_repo_with_worktrees_is_its_own_project() {
        let tmp = TempDir::new();
        let fuente = repo(&tmp, "fuente");
        git(
            &tmp.real,
            &["clone", "-q", "--bare", fuente.to_str().unwrap(), "foo.git"],
        );
        let bare = tmp.real.join("foo.git");
        git(
            &bare,
            &["config", "remote.origin.url", "git@github.com:javi/foo.git"],
        );
        let wt = tmp.real.join("foo-main");
        git(
            &bare,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "main"],
        );
        // La carpeta común no se llama `.git`: el proyecto es ella misma, no su padre.
        let (ubicacion, de_github) = ubicar_con_origin(&tmp.dir("foo-main/src"));
        assert_eq!(
            ubicacion,
            Ubicacion {
                proyecto: ProyectoId::Repo(bare.clone()),
                worktree: Some((wt, "main".into())),
            }
        );
        assert_eq!(de_github.as_deref(), Some("javi/foo"));
        assert_eq!(origin(&bare).as_deref(), Some("javi/foo"));
    }

    #[test]
    fn outside_git_is_sueltas() {
        let tmp = TempDir::new();
        let sueltas = Ubicacion {
            proyecto: ProyectoId::Sueltas,
            worktree: None,
        };
        // La carpeta temporal no está dentro de un repo.
        assert_eq!(ubicar(&tmp.dir("nada/adentro")), sueltas);
        // Una ruta relativa no se resuelve contra la carpeta del proceso.
        assert_eq!(ubicar(Path::new("relativa")), sueltas);
        assert_eq!(ubicar_con_origin(&tmp.real), (sueltas, None));
    }

    #[test]
    fn origin_reads_github_urls() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        // Sin `origin`.
        assert_eq!(origin(&root), None);
        // Otro remoto no cuenta.
        git(
            &root,
            &["remote", "add", "otro", "git@github.com:alguien/otro.git"],
        );
        assert_eq!(origin(&root), None);
        git(&root, &["remote", "add", "origin", "x"]);
        for url in [
            "git@github.com:dueño/repo.git",
            "git@github.com:dueño/repo",
            "https://github.com/dueño/repo.git",
            "https://github.com/dueño/repo",
            "ssh://git@github.com/dueño/repo",
            "ssh://git@github.com/dueño/repo.git",
        ] {
            git(&root, &["remote", "set-url", "origin", url]);
            assert_eq!(origin(&root).as_deref(), Some("dueño/repo"), "{url}");
        }
        for url in [
            "git@gitlab.com:dueño/repo.git",
            "https://gitlab.com/dueño/repo",
            "https://github.com/dueño",
            "https://github.com/dueño/repo/otra",
            "/una/carpeta/local",
        ] {
            git(&root, &["remote", "set-url", "origin", url]);
            assert_eq!(origin(&root), None, "{url}");
        }

        // Desde un worktree se lee la configuración común, y `ubicar_con_origin` da las dos cosas.
        git(
            &root,
            &[
                "remote",
                "set-url",
                "origin",
                "git@github.com:javi/tsuba.git",
            ],
        );
        let wt = tmp.real.join("wt");
        git(
            &root,
            &["worktree", "add", "-q", "-b", "otra", wt.to_str().unwrap()],
        );
        assert_eq!(origin(&wt).as_deref(), Some("javi/tsuba"));
        // `origin` no sube a buscar un `.git`: una subcarpeta no es un proyecto.
        assert_eq!(origin(&tmp.dir("repo/src")), None);
        let (ubicacion, de_github) = ubicar_con_origin(&wt);
        assert_eq!(ubicacion.proyecto, ProyectoId::Repo(root));
        assert_eq!(de_github.as_deref(), Some("javi/tsuba"));
    }

    #[test]
    fn the_default_name() {
        let tsuba = ProyectoId::Repo(PathBuf::from("/Users/javi/Sites/tsuba"));
        assert_eq!(nombre_por_omision(&tsuba, Some("javi/tsuba")), "javi/tsuba");
        assert_eq!(nombre_por_omision(&tsuba, None), "tsuba");
        assert_eq!(nombre_por_omision(&ProyectoId::Sueltas, None), "Sueltas");
        assert_eq!(
            nombre_por_omision(&ProyectoId::Sueltas, Some("javi/tsuba")),
            "Sueltas"
        );
    }

    #[test]
    fn a_project_id_round_trips_through_json() {
        for id in [
            ProyectoId::Repo(PathBuf::from("/a/tsuba")),
            ProyectoId::Sueltas,
        ] {
            let json = serde_json::to_string(&id).expect("a json");
            assert_eq!(
                serde_json::from_str::<ProyectoId>(&json).expect("de json"),
                id
            );
        }
    }

    #[test]
    fn the_new_folder_is_a_sibling_with_the_branch_sanitized() {
        assert_eq!(
            carpeta_nueva(Path::new("/a/b/tsuba"), "feat/ñu x"),
            PathBuf::from("/a/b/tsuba-feat--u-x")
        );
        assert_eq!(
            carpeta_nueva(Path::new("/a/b/tsuba"), "v1.2_pie-x"),
            PathBuf::from("/a/b/tsuba-v1.2_pie-x")
        );
    }

    #[test]
    fn a_branch_that_is_not_a_plain_name_is_rejected_before_git() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        git(&root, &["config", "branch.main.remote", "origin"]);
        git(&root, &["config", "branch.main.merge", "refs/heads/main"]);
        // `@{-1}` es la rama anterior: `check-ref-format --branch` la expande a «otra».
        git(&root, &["checkout", "-q", "-b", "otra"]);
        git(&root, &["checkout", "-q", "main"]);
        let ramas = git(&root, &["branch", "--list"]);
        for rama in [
            "--unset-upstream",
            "-x",
            "-",
            "",
            "a..b",
            "HEAD",
            "@{-1}",
            "con espacio",
        ] {
            let error = crear_worktree(&root, rama).expect_err(rama);
            assert!(
                error.contains("no es un nombre de rama válido"),
                "{rama:?}: {error}"
            );
            assert!(!carpeta_nueva(&root, rama).exists(), "{rama:?}");
        }
        // Nada cambió: ni el upstream de `main` ni las ramas.
        assert_eq!(git(&root, &["config", "branch.main.remote"]), "origin");
        assert_eq!(
            git(&root, &["config", "branch.main.merge"]),
            "refs/heads/main"
        );
        assert_eq!(git(&root, &["branch", "--list"]), ramas);
        assert_eq!(worktrees(&root).expect("lista").len(), 1);
    }

    #[test]
    fn git_ignores_a_repo_exported_by_the_shell() {
        // Un shell que exporta `GIT_DIR` (o `GIT_WORK_TREE`, `GIT_INDEX_FILE`) haría que `git -C <root>` mirara otro
        // repositorio. La prueba no los exporta (el entorno del proceso es de todas las pruebas): revisa que el
        // `Command` los quite.
        let git = git_en(Path::new("/"));
        let quitadas: Vec<&std::ffi::OsStr> = git
            .get_envs()
            .filter(|(_, valor)| valor.is_none())
            .map(|(clave, _)| clave)
            .collect();
        for clave in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            assert!(quitadas.contains(&std::ffi::OsStr::new(clave)), "{clave}");
        }
    }

    #[test]
    fn worktrees_are_listed_and_created() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        assert_eq!(
            worktrees(&root).expect("lista"),
            vec![Worktree {
                dir: root.clone(),
                rama: Some("main".into()),
                principal: true,
            }]
        );

        // Una rama nueva: con `-b`, en la carpeta hermana.
        let nueva = crear_worktree(&root, "feat/x").expect("crea");
        assert_eq!(nueva, tmp.real.join("repo-feat-x"));
        assert!(nueva.join("LEEME").is_file());
        assert_eq!(
            ubicar(&nueva).worktree,
            Some((nueva.clone(), "feat/x".into()))
        );

        // Una rama que ya existe: sin `-b` (con `-b` git se negaría).
        git(&root, &["branch", "otra"]);
        let otra = crear_worktree(&root, "otra").expect("crea");
        assert_eq!(otra, tmp.real.join("repo-otra"));
        assert_eq!(ubicar(&otra).worktree, Some((otra.clone(), "otra".into())));

        // Uno con HEAD suelto, y otro cuya carpeta ya no está (`prunable`): se listan igual.
        let suelto = tmp.real.join("suelto");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                suelto.to_str().unwrap(),
            ],
        );
        let perdido = tmp.real.join("perdido");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "perdida",
                perdido.to_str().unwrap(),
            ],
        );
        fs::remove_dir_all(&perdido).expect("borrar");

        let lista = worktrees(&root).expect("lista");
        let esperada = vec![
            Worktree {
                dir: root.clone(),
                rama: Some("main".into()),
                principal: true,
            },
            Worktree {
                dir: nueva.clone(),
                rama: Some("feat/x".into()),
                principal: false,
            },
            Worktree {
                dir: otra,
                rama: Some("otra".into()),
                principal: false,
            },
            Worktree {
                dir: suelto,
                rama: None,
                principal: false,
            },
            Worktree {
                dir: perdido,
                rama: Some("perdida".into()),
                principal: false,
            },
        ];
        // git ordena los worktrees por su nombre interno: se comparan sin orden, con el principal primero.
        assert_eq!(lista[0], esperada[0]);
        for wt in &esperada {
            assert!(lista.contains(wt), "falta {wt:?} en {lista:?}");
        }
        assert_eq!(lista.len(), esperada.len());
        // Desde un worktree la lista es la misma.
        assert_eq!(worktrees(&nueva).expect("lista"), lista);

        // Un error de git vuelve en una línea: la rama ya tiene su worktree.
        let error = crear_worktree(&root, "feat/x").expect_err("ya existe");
        assert!(!error.is_empty() && !error.contains('\n'), "{error:?}");
        // Fuera de un repo, `worktrees` da error.
        assert!(worktrees(&tmp.dir("nada")).is_err());
    }
}
