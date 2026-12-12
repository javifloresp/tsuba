//! El proyecto de la capa (G6): el repositorio de GitHub del panel con foco, con su raíz y su `origin`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Un repositorio de GitHub: su raíz en el disco y `dueño/nombre`.
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    pub root: PathBuf,
    pub owner: String,
    pub name: String,
}

/// Cómo empieza la ruta `dueño/nombre` en un remoto de `github.com`, en sus tres formas. El host va entero y seguido de
/// `:` o `/`: `github.com.evil.io` o `github.example.com` no pasan.
const GITHUB: [&str; 3] = [
    "git@github.com:",
    "https://github.com/",
    "ssh://git@github.com/",
];

/// El dueño y el nombre de un remoto de `github.com` (`git@github.com:o/r.git`, `https://github.com/o/r`,
/// `ssh://git@github.com/o/r.git`, con o sin `.git` y `/` final); `None` para otro host. Los dos van a la URL de la API
/// tal cual: solo se aceptan letras, números, `-`, `_` y `.`, y nunca solo puntos.
///
/// En HTTPS se salta el usuario (`https://ana@github.com/o/r`, `https://ana:token@…`), si no lleva `/`. Un alias de SSH
/// (`git@github-trabajo:o/r`) no pasa: el host real está en `~/.ssh/config`.
pub fn de_remoto(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let sin_usuario = url
        .strip_prefix("https://")
        .and_then(|resto| resto.split_once('@'))
        .filter(|(usuario, _)| !usuario.contains('/'))
        .map(|(_, resto)| format!("https://{resto}"));
    let url = sin_usuario.as_deref().unwrap_or(url);
    let ruta = GITHUB.iter().find_map(|p| url.strip_prefix(p))?;
    let ruta = ruta.trim_end_matches('/');
    let ruta = ruta.strip_suffix(".git").unwrap_or(ruta);
    let (owner, name) = ruta.split_once('/')?;
    let parte = |s: &str| {
        !s.is_empty()
            && !s.chars().all(|c| c == '.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (parte(owner) && parte(name)).then(|| (owner.into(), name.into()))
}

/// El repositorio de GitHub de la carpeta `cwd`: su raíz (`git rev-parse --show-toplevel`) y su `origin`. Corre `git`:
/// solo en un hilo, nunca en el bucle del protocolo.
pub fn del_panel(cwd: &Path) -> Option<Repo> {
    let root = salida(git(cwd).args(["rev-parse", "--show-toplevel"]))?;
    let root = PathBuf::from(root.trim_end_matches('\n'));
    let (owner, name) = de_remoto(&salida(git(&root).args(["remote", "get-url", "origin"]))?)?;
    Some(Repo { root, owner, name })
}

/// La rama de una carpeta y el commit en que está.
#[derive(Clone, Debug, PartialEq)]
pub struct Rama {
    /// `None` con la cabeza suelta (un `checkout` de un commit).
    pub nombre: Option<String>,
    pub sha: String,
}

/// La rama de `dir` y su commit (`git rev-parse HEAD --abbrev-ref HEAD`); `None` fuera de un repo o sin commits. Corre
/// `git`: solo en un hilo.
pub fn rama(dir: &Path) -> Option<Rama> {
    let out = salida(git(dir).args(["rev-parse", "HEAD", "--abbrev-ref", "HEAD"]))?;
    let mut lineas = out.lines();
    let sha = lineas.next()?.to_string();
    let nombre = lineas.next().filter(|n| *n != "HEAD").map(String::from);
    Some(Rama { nombre, sha })
}

/// `git -C <dir>`, sin entrada y sin errores heredados. Sin `GIT_DIR`, `GIT_WORK_TREE` ni `GIT_INDEX_FILE`: si el
/// entorno del plugin trae los de otro repo, `-C` no basta.
pub(crate) fn git(dir: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    git
}

/// Lo que escribió `cmd`, si terminó bien.
fn salida(cmd: &mut Command) -> Option<String> {
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use super::*;

    fn pair(owner: &str, name: &str) -> Option<(String, String)> {
        Some((owner.into(), name.into()))
    }

    #[test]
    fn github_remotes_parse() {
        for url in [
            "git@github.com:o/r.git",
            "git@github.com:o/r",
            "git@github.com:o/r/",
            "https://github.com/o/r.git",
            "https://github.com/o/r",
            "https://github.com/o/r/",
            "https://github.com/o/r.git/",
            "ssh://git@github.com/o/r.git",
            "ssh://git@github.com/o/r",
            "ssh://git@github.com/o/r/",
            // Como sale de `git remote get-url`, con su salto de línea.
            "git@github.com:o/r.git\n",
            // Con el usuario (o usuario y token) en la URL, como la deja un `git clone` con credenciales.
            "https://ana@github.com/o/r.git",
            "https://ana@github.com/o/r",
            "https://ana:ghp_x@github.com/o/r.git",
        ] {
            assert_eq!(de_remoto(url), pair("o", "r"), "{url:?}");
        }
        assert_eq!(
            de_remoto("git@github.com:estudio-ana/tsuba.app.git"),
            pair("estudio-ana", "tsuba.app")
        );
    }

    #[test]
    fn non_github_remotes_are_not_projects() {
        for url in [
            "git@gitlab.com:o/r.git",
            "https://github.example.com/o/r",
            "https://github.com.evil.io/o/r",
            "git@github.com.evil.io:o/r.git",
            "ssh://git@github.com.evil.io/o/r.git",
            "http://github.com/o/r",
            // Sin dueño o sin nombre, o con más de dos partes.
            "https://github.com/o",
            "https://github.com//r",
            "https://github.com/o/r/pulls",
            // Lo que iría a dar a la URL de la API tal cual.
            "https://github.com/o/r?x=1",
            "https://github.com/o/..",
            "",
            // El usuario no cambia el host.
            "https://ana@github.com.evil.io/o/r",
            "https://github.com@evil.io/o/r",
            "https://a/b@github.com/o/r",
            // Un alias de SSH (`Host github-trabajo` en ~/.ssh/config) no se resuelve: no se sabe que es github.com.
            "git@github-trabajo:o/r.git",
        ] {
            assert_eq!(de_remoto(url), None, "{url:?}");
        }
    }

    /// `git` para las pruebas: sin el repo que exporte el shell.
    fn run_git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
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

    #[test]
    fn a_repo_from_a_scratch_git() {
        let dir = std::env::temp_dir().join(format!("tsuba-github-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sub = dir.join("src/dentro");
        fs::create_dir_all(&sub).unwrap();
        run_git(&dir, &["init", "-q"]);
        run_git(&dir, &["remote", "add", "origin", "git@github.com:o/r.git"]);
        // Desde una subcarpeta: la raíz es la del repositorio, como la da git (en la Mac, con `/private`).
        assert_eq!(
            del_panel(&sub),
            Some(Repo {
                root: fs::canonicalize(&dir).unwrap(),
                owner: "o".into(),
                name: "r".into(),
            })
        );
        // Otro host: no es un proyecto de la capa. Y una carpeta sin repositorio, tampoco.
        run_git(
            &dir,
            &["remote", "set-url", "origin", "git@gitlab.com:o/r.git"],
        );
        assert_eq!(del_panel(&sub), None);
        assert_eq!(del_panel(Path::new("/")), None);
        let _ = fs::remove_dir_all(&dir);

        // El entorno git limpio: un shell que exporta `GIT_DIR` (o `GIT_WORK_TREE`, `GIT_INDEX_FILE`) haría que
        // `git -C` mirara otro repositorio. La prueba no los exporta (el entorno es de todas las pruebas): revisa que
        // el `Command` los quite.
        let git = git(Path::new("/"));
        let quitadas: Vec<&OsStr> = git
            .get_envs()
            .filter(|(_, valor)| valor.is_none())
            .map(|(clave, _)| clave)
            .collect();
        for clave in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            assert!(quitadas.contains(&OsStr::new(clave)), "{clave}");
        }
    }

    #[test]
    fn the_branch_and_its_commit() {
        let dir = std::env::temp_dir().join(format!("tsuba-github-rama-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-q", "-b", "main"]);
        // Sin commits no hay rama que mirar.
        assert_eq!(rama(&dir), None);
        run_git(
            &dir,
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
        let r = rama(&dir).unwrap();
        assert_eq!(r.nombre.as_deref(), Some("main"));
        assert_eq!(r.sha.len(), 40, "{r:?}");
        // Con la cabeza suelta, sin nombre.
        run_git(&dir, &["checkout", "-q", "--detach"]);
        assert_eq!(rama(&dir).unwrap().nombre, None);
        let _ = fs::remove_dir_all(&dir);
    }
}
