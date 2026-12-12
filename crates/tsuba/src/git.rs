//! La rama de git de una carpeta, leída de los archivos del repositorio: sin procesos ni crates. Nunca entra en
//! pánico: lo que no se puede leer da `None`.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// Lo más que se lee de un HEAD o de un `.git` archivo: los dos son de una línea.
const MAX_READ: u64 = 4096;
/// Cuántos caracteres del sha se ven con un HEAD suelto.
const SHORT_SHA: usize = 7;

/// La rama de `dir`: sube hasta el primer `.git`. Si es carpeta, lee su HEAD; si es archivo («gitdir: …», un
/// worktree o un submódulo), el HEAD de la carpeta a la que apunta, con la ruta relativa al `.git`. Con HEAD suelto
/// da los primeros 7 caracteres del sha. `None` si no hay `.git`, si algo no se puede leer o no tiene la forma de
/// git, y con una ruta relativa, que no se resuelve contra la carpeta del proceso.
pub fn branch_of(dir: &Path) -> Option<String> {
    if !dir.is_absolute() {
        return None;
    }
    let git = find_git(dir)?;
    let head = if git.is_dir() {
        git.join("HEAD")
    } else {
        gitdir(&git)?.join("HEAD")
    };
    parse_head(&read_small(&head)?)
}

/// La carpeta a la que apunta un `.git` archivo («gitdir: …», un worktree o un submódulo), con la ruta relativa al
/// `.git`. `None` si no dice `gitdir:` o lo dice vacío.
pub(crate) fn gitdir(git: &Path) -> Option<PathBuf> {
    let text = read_small(git)?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    // `join` con una ruta absoluta la toma tal cual.
    Some(git.parent()?.join(target))
}

/// El primer `.git` de `dir` hacia arriba, sea carpeta, archivo o enlace (aunque esté roto). Si algo en el camino
/// no se puede revisar, `None`: seguir subiendo daría la rama de otro repositorio.
pub(crate) fn find_git(dir: &Path) -> Option<PathBuf> {
    for at in dir.ancestors() {
        let git = at.join(".git");
        match git.symlink_metadata() {
            Ok(_) => return Some(git),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    None
}

/// Un archivo de git de una línea, como texto. Solo si es un archivo: abrir una FIFO esperaría para siempre.
pub(crate) fn read_small(path: &Path) -> Option<String> {
    read_upto(path, MAX_READ)
}

/// Los primeros `max` bytes de un archivo de git, como texto; `None` si no es un archivo o no se puede leer.
pub(crate) fn read_upto(path: &Path, max: u64) -> Option<String> {
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(max)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// Lo que se ve de un HEAD: la rama de «ref: refs/heads/…», cualquier otra referencia entera o el sha corto. La
/// basura, nada: tampoco un nombre con caracteres de control, que se dibuja en el pie.
pub(crate) fn parse_head(head: &str) -> Option<String> {
    let line = head.lines().next()?.trim();
    let name = match line.strip_prefix("ref:") {
        Some(reference) => {
            let reference = reference.trim();
            reference.strip_prefix("refs/heads/").unwrap_or(reference)
        }
        // Un sha de SHA-1 o de SHA-256, todo ASCII: el corte cae entre caracteres.
        None if matches!(line.len(), 40 | 64) && line.bytes().all(|b| b.is_ascii_hexdigit()) => {
            &line[..SHORT_SHA]
        }
        None => return None,
    };
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

/// La rama del panel con foco y la carpeta que sigue. Aquí no se lee nada: `follow` dice qué carpeta leer y la app
/// corre `branch_of` fuera del hilo de la interfaz (un montaje lento o colgado no congela la terminal); el resultado
/// vuelve por `landed`. Se lee cuando la carpeta cambia o cuando se pide (`reread`), nunca por nada más, y a lo más
/// una lectura a la vez.
#[derive(Default)]
pub struct Branch {
    dir: Option<PathBuf>,
    name: Option<String>,
    /// Se pidió volver a leer aunque la carpeta sea la misma: la rama pudo cambiar con un `git checkout`.
    stale: bool,
    /// Hay una lectura en vuelo.
    reading: bool,
    /// Hizo falta leer mientras había una en vuelo: al volver ésta se lee una vez más.
    again: bool,
}

impl Branch {
    /// Sigue a la carpeta `dir` y da la carpeta que hay que leer, si hay que leer: si cambió o si se pidió con
    /// `reread`, y no hay otra lectura en vuelo (entonces se lee al volver ésa). Mientras llega la rama nueva se ve
    /// la anterior, sin parpadeo al moverse dentro del repo; sin carpeta no hay rama.
    pub fn follow(&mut self, dir: Option<&Path>) -> Option<PathBuf> {
        let moved = dir != self.dir.as_deref();
        if !moved && !self.stale {
            return None;
        }
        self.stale = false;
        if moved {
            self.dir = dir.map(Path::to_path_buf);
        }
        let Some(dir) = &self.dir else {
            self.name = None;
            return None;
        };
        if self.reading {
            self.again = true;
            return None;
        }
        self.reading = true;
        Some(dir.clone())
    }

    /// La rama que dio la lectura de `dir`. Se aplica solo si el foco sigue en esa carpeta; si hizo falta otra
    /// lectura mientras ésta iba, el siguiente `follow` la pide.
    pub fn landed(&mut self, dir: &Path, name: Option<String>) {
        self.reading = false;
        if self.dir.as_deref() == Some(dir) {
            self.name = name;
        }
        if self.again {
            self.again = false;
            self.stale = true;
        }
    }

    /// El siguiente `follow` vuelve a leer git aunque la carpeta no cambie: el panel con foco avisó su carpeta
    /// (OSC 7) o se preguntó por ella (`Refresh`), y la rama pudo cambiar sin que la carpeta cambiara.
    pub fn reread(&mut self) {
        self.stale = true;
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Una carpeta temporal que se borra al soltarla. Cada una lleva el pid y un contador: las pruebas corren en
    /// paralelo.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("tsuba-git-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("carpeta temporal");
            // La carpeta temporal de la Mac es un enlace (/var → /private/var): se trabaja con la ruta real.
            TempDir(path.canonicalize().expect("ruta real"))
        }

        /// Escribe `text` en `rel`, con las carpetas que falten.
        fn write(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().expect("tiene carpeta")).expect("carpetas");
            fs::write(&path, text).expect("escribir");
            path
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(&path).expect("carpetas");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const SHA: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    #[test]
    fn branch_from_head_ref() {
        let tmp = TempDir::new();
        tmp.write("repo/.git/HEAD", "ref: refs/heads/main\n");
        let repo = tmp.0.join("repo");
        assert_eq!(branch_of(&repo).as_deref(), Some("main"));
        // Desde una subcarpeta también: sube hasta el primer `.git`.
        let deep = tmp.dir("repo/src/deep");
        assert_eq!(branch_of(&deep).as_deref(), Some("main"));
        // Una rama con barras se ve entera.
        tmp.write("repo/.git/HEAD", "ref: refs/heads/feat/pie\n");
        assert_eq!(branch_of(&deep).as_deref(), Some("feat/pie"));
        // El `.git` más cercano gana: un repo dentro de otro da la rama del de adentro.
        tmp.write("repo/src/.git/HEAD", "ref: refs/heads/dentro");
        assert_eq!(branch_of(&deep).as_deref(), Some("dentro"));
    }

    #[test]
    fn branch_of_worktree_and_detached() {
        let tmp = TempDir::new();
        // Un worktree: `.git` es un archivo que apunta a su carpeta de git, con ruta absoluta.
        let gitdir = tmp.0.join("main/.git/worktrees/pie");
        tmp.write("main/.git/worktrees/pie/HEAD", "ref: refs/heads/v1/pie\n");
        tmp.write("wt/.git", &format!("gitdir: {}\n", gitdir.display()));
        let sub = tmp.dir("wt/crates");
        assert_eq!(branch_of(&sub).as_deref(), Some("v1/pie"));
        // Con ruta relativa: se lee desde la carpeta del `.git`, como un submódulo.
        tmp.write("main/.git/modules/sub/HEAD", "ref: refs/heads/sub\n");
        tmp.write("main/sub/.git", "gitdir: ../.git/modules/sub");
        assert_eq!(branch_of(&tmp.0.join("main/sub")).as_deref(), Some("sub"));

        // HEAD suelto: los primeros 7 caracteres del sha.
        tmp.write("suelto/.git/HEAD", &format!("{SHA}\n"));
        assert_eq!(branch_of(&tmp.0.join("suelto")).as_deref(), Some("a1b2c3d"));
        // El de sha-256 también.
        let sha256 = "f".repeat(64);
        tmp.write("suelto/.git/HEAD", &sha256);
        assert_eq!(branch_of(&tmp.0.join("suelto")).as_deref(), Some("fffffff"));

        // Sin `.git` hasta la raíz no hay rama. (La carpeta temporal no está dentro de un repo.)
        assert_eq!(branch_of(&tmp.dir("nada/adentro")), None);
    }

    #[test]
    fn branch_of_never_panics_on_broken_repos() {
        let tmp = TempDir::new();
        // El `.git` archivo apunta a una carpeta que no existe.
        tmp.write("perdido/.git", "gitdir: /no/existe/en/ninguna/parte\n");
        assert_eq!(branch_of(&tmp.0.join("perdido")), None);
        // El `.git` archivo no dice `gitdir:`, o lo dice vacío.
        tmp.write("raro/.git", "hola\n");
        assert_eq!(branch_of(&tmp.0.join("raro")), None);
        tmp.write("vacio/.git", "gitdir:   \n");
        assert_eq!(branch_of(&tmp.0.join("vacio")), None);
        // HEAD con basura, vacío, con un sha corto, con bytes que no son UTF-8 o con caracteres de control.
        for head in [
            "basura",
            "",
            "ref:",
            "ref: refs/heads/",
            "a1b2c3d",
            "ref: refs/heads/\u{1b}[31m",
        ] {
            tmp.write("mal/.git/HEAD", head);
            assert_eq!(branch_of(&tmp.0.join("mal")), None, "{head:?}");
        }
        fs::write(tmp.0.join("mal/.git/HEAD"), [0xff, 0xfe, 0x00]).expect("escribir");
        assert_eq!(branch_of(&tmp.0.join("mal")), None);
        // `.git` carpeta sin HEAD.
        tmp.dir("sinhead/.git");
        assert_eq!(branch_of(&tmp.0.join("sinhead")), None);
        // HEAD es una carpeta.
        tmp.dir("headdir/.git/HEAD");
        assert_eq!(branch_of(&tmp.0.join("headdir")), None);
        // Una ruta relativa no se resuelve contra la carpeta del proceso.
        assert_eq!(branch_of(Path::new("relativa")), None);
        assert_eq!(branch_of(Path::new("")), None);
    }

    #[cfg(unix)]
    #[test]
    fn branch_of_follows_symlinks_and_tolerates_unreadable() {
        use std::os::unix::ffi::OsStringExt;
        use std::os::unix::fs::{PermissionsExt, symlink};

        let tmp = TempDir::new();
        // `.git` enlazado a la carpeta de git real.
        tmp.write("real/HEAD", "ref: refs/heads/enlazada\n");
        tmp.dir("enlace");
        symlink(tmp.0.join("real"), tmp.0.join("enlace/.git")).expect("enlace");
        assert_eq!(
            branch_of(&tmp.0.join("enlace")).as_deref(),
            Some("enlazada")
        );
        // Un enlace roto es el primer `.git`: no se sigue subiendo.
        tmp.write(".git/HEAD", "ref: refs/heads/afuera\n");
        tmp.dir("roto");
        symlink(tmp.0.join("no-existe"), tmp.0.join("roto/.git")).expect("enlace");
        assert_eq!(branch_of(&tmp.0.join("roto")), None);
        // HEAD es una FIFO: abrirla esperaría a quien escriba, para siempre. Lo que no es un archivo no se abre.
        tmp.dir("fifo/.git");
        let fifo = std::ffi::CString::new(tmp.0.join("fifo/.git/HEAD").into_os_string().into_vec())
            .expect("sin NUL");
        // SAFETY: `fifo` es una cadena C válida que vive durante la llamada.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0, "mkfifo");
        assert_eq!(branch_of(&tmp.0.join("fifo")), None);
        // Un HEAD que no se puede leer. Como root sí se podría: entonces la prueba no dice nada y se salta.
        let head = tmp.write("cerrado/.git/HEAD", "ref: refs/heads/main\n");
        fs::set_permissions(&head, fs::Permissions::from_mode(0o000)).expect("permisos");
        if fs::read(&head).is_err() {
            assert_eq!(branch_of(&tmp.0.join("cerrado")), None);
        }
        fs::set_permissions(&head, fs::Permissions::from_mode(0o644)).expect("permisos");
    }

    /// Lo que haría la app con una lectura pedida: `branch_of` en el mismo hilo y el resultado de vuelta.
    fn read_now(branch: &mut Branch, asked: Option<PathBuf>) {
        let dir = asked.expect("pide una lectura");
        let name = branch_of(&dir);
        branch.landed(&dir, name);
    }

    #[test]
    fn branch_reads_on_a_new_folder_or_when_asked() {
        let tmp = TempDir::new();
        tmp.write("a/.git/HEAD", "ref: refs/heads/main\n");
        tmp.write("b/.git/HEAD", "ref: refs/heads/otra\n");
        let (a, b) = (tmp.0.join("a"), tmp.0.join("b"));
        let mut branch = Branch::default();
        assert_eq!(branch.name(), None);
        let asked = branch.follow(Some(&a));
        read_now(&mut branch, asked);
        assert_eq!(branch.name(), Some("main"));
        // La misma carpeta no vuelve a leer git, aunque la rama haya cambiado en el disco.
        tmp.write("a/.git/HEAD", "ref: refs/heads/nueva\n");
        assert_eq!(branch.follow(Some(&a)), None);
        assert_eq!(branch.name(), Some("main"));
        // Si se pide (un OSC 7 o un `Refresh` del panel con foco), la misma carpeta sí se vuelve a leer, una vez.
        branch.reread();
        let asked = branch.follow(Some(&a));
        read_now(&mut branch, asked);
        assert_eq!(branch.name(), Some("nueva"));
        tmp.write("a/.git/HEAD", "ref: refs/heads/tercera\n");
        assert_eq!(branch.follow(Some(&a)), None);
        assert_eq!(branch.name(), Some("nueva"));
        // Otra carpeta sí, y al volver se lee de nuevo.
        let asked = branch.follow(Some(&b));
        read_now(&mut branch, asked);
        assert_eq!(branch.name(), Some("otra"));
        let asked = branch.follow(Some(&a));
        read_now(&mut branch, asked);
        assert_eq!(branch.name(), Some("tercera"));
        // Sin carpeta, sin rama y sin lectura, también tras pedir que se relea.
        branch.reread();
        assert_eq!(branch.follow(None), None);
        assert_eq!(branch.name(), None);
        branch.reread();
        assert_eq!(branch.follow(None), None);
        assert_eq!(branch.name(), None);
    }

    #[test]
    fn branch_reads_off_the_ui_thread_one_at_a_time() {
        let (a, b) = (Path::new("/repo/a"), Path::new("/repo/b"));
        let mut branch = Branch::default();

        // Una carpeta nueva pide una lectura; mientras va, nada más se lee y la rama sigue sin verse.
        assert_eq!(branch.follow(Some(a)), Some(a.to_path_buf()));
        assert_eq!(branch.follow(Some(a)), None);
        assert_eq!(branch.name(), None);
        // Llega para la misma carpeta: se aplica, y no se pide otra.
        branch.landed(a, Some("main".into()));
        assert_eq!(branch.name(), Some("main"));
        assert_eq!(branch.follow(Some(a)), None);

        // Se pide releer con una lectura en vuelo: al volver ésta, se lee una vez más, y solo una.
        branch.reread();
        assert_eq!(branch.follow(Some(a)), Some(a.to_path_buf()));
        branch.reread();
        assert_eq!(branch.follow(Some(a)), None, "ya hay una en vuelo");
        branch.reread();
        assert_eq!(branch.follow(Some(a)), None, "ya hay una en vuelo");
        branch.landed(a, Some("main".into()));
        assert_eq!(
            branch.follow(Some(a)),
            Some(a.to_path_buf()),
            "la que faltó"
        );
        branch.landed(a, Some("nueva".into()));
        assert_eq!(branch.name(), Some("nueva"));
        assert_eq!(branch.follow(Some(a)), None);

        // El foco cambia de carpeta con una lectura en vuelo: la rama vieja se ve hasta que llega la nueva (sin
        // parpadeo), el resultado de la carpeta anterior se tira y se lee la nueva.
        branch.reread();
        assert_eq!(branch.follow(Some(a)), Some(a.to_path_buf()));
        assert_eq!(branch.follow(Some(b)), None, "ya hay una en vuelo");
        branch.landed(a, Some("de-a".into()));
        assert_eq!(
            branch.name(),
            Some("nueva"),
            "la de «a» ya no es la del foco"
        );
        assert_eq!(branch.follow(Some(b)), Some(b.to_path_buf()));
        branch.landed(b, Some("de-b".into()));
        assert_eq!(branch.name(), Some("de-b"));

        // Un resultado que llega cuando el foco ya no tiene carpeta se tira, y no se pide nada más.
        assert_eq!(branch.follow(Some(a)), Some(a.to_path_buf()));
        assert_eq!(branch.follow(None), None);
        assert_eq!(branch.name(), None);
        branch.landed(a, Some("de-a".into()));
        assert_eq!(branch.name(), None);
        assert_eq!(branch.follow(None), None);

        // Sin repo (`branch_of` dio `None`) no hay rama.
        assert_eq!(branch.follow(Some(b)), Some(b.to_path_buf()));
        branch.landed(b, None);
        assert_eq!(branch.name(), None);
    }
}
