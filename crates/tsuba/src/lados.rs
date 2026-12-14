//! Los lados: cada proyecto elige uno, y sus terminales abren Claude Code y Codex con la carpeta de cuentas de ese
//! lado. La lista se guarda en `<estado>/lados.json`; las carpetas de cada lado viven en `base` (`carpeta`).
//!
//! El lado por omisión no tiene carpeta propia: sus terminales no reciben variables (`entorno`), así que las
//! herramientas usan su carpeta de siempre. Tsuba nunca lee ni guarda una credencial: solo dice dónde buscarlas.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// La versión del archivo: otra se ignora.
pub const VERSION: u32 = 1;
/// El archivo, en la carpeta de estado.
pub const FILE: &str = "lados.json";

/// El nombre de la carpeta de un lado, dentro de `base`: minúsculas ASCII y guiones (`nuevo_id`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LadoId(pub String);

/// Un lado con carpeta propia.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lado {
    pub id: LadoId,
    pub nombre: String,
    pub kanji: char,
}

/// El lado por omisión: se puede renombrar y cambiar su kanji, pero no tiene carpeta.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Omision {
    /// El nombre que escribió la persona; vacío, la interfaz muestra el del catálogo (`lado-omision`).
    pub nombre: String,
    pub kanji: char,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lados {
    pub version: u32,
    pub omision: Omision,
    pub otros: Vec<Lado>,
}

/// De esta versión, con el lado por omisión sin nombre propio y ningún otro: lo que se guarde de ella se vuelve a
/// leer.
impl Default for Lados {
    fn default() -> Lados {
        Lados {
            version: VERSION,
            omision: Omision {
                nombre: String::new(),
                kanji: '公',
            },
            otros: Vec::new(),
        }
    }
}

impl Lados {
    pub fn buscar(&self, id: &LadoId) -> Option<&Lado> {
        self.otros.iter().find(|l| &l.id == id)
    }
}

/// La lista de `<state>/lados.json`. Sin archivo, uno roto o de otra versión: `Lados::default()`. Lee el disco: nunca
/// en el hilo de la interfaz.
pub fn leer(state: &Path) -> Lados {
    let path = state.join(FILE);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Lados::default(),
        Err(err) => {
            eprintln!("tsuba: no se pudo leer {}: {err}", path.display());
            return Lados::default();
        }
    };
    match serde_json::from_slice::<Lados>(&text) {
        Ok(lados) if lados.version == VERSION => lados,
        Ok(lados) => {
            eprintln!(
                "tsuba: {} es de la versión {} y no de la {VERSION}: se ignora",
                path.display(),
                lados.version
            );
            Lados::default()
        }
        Err(err) => {
            eprintln!(
                "tsuba: {} no se entiende ({err}): se ignora",
                path.display()
            );
            Lados::default()
        }
    }
}

/// Escribe `<state>/lados.json` como `proyectos::escribir`: un temporal propio (pid y cuenta) con permisos 0600, bajado
/// al disco y luego renombrado, así quien lea nunca ve medio archivo. La carpeta de estado se crea si falta.
pub fn guardar(state: &Path, lados: &Lados) -> io::Result<()> {
    static CUENTA: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(state)?;
    let path = state.join(FILE);
    let n = CUENTA.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{n}.tmp", std::process::id()));
    let escrito = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(lados)?)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if escrito.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    escrito
}

/// Donde viven las carpetas de los lados: `$XDG_DATA_HOME/tsuba/lados` si es una ruta absoluta (una relativa se
/// ignora, como en `tsuba_sesion::state_dir`) y, si no, `~/.local/share/tsuba/lados`. `tsuba-dev` en desarrollo.
pub fn base(xdg_data: Option<&OsStr>, home: Option<&OsStr>, dev: bool) -> PathBuf {
    xdg_data
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".local/share"))
        .join(if dev { "tsuba-dev" } else { "tsuba" })
        .join("lados")
}

/// La carpeta del lado `id`; la de Claude Code y la de Codex van debajo (`entorno`).
pub fn carpeta(base: &Path, id: &LadoId) -> PathBuf {
    base.join(&id.0)
}

/// Las variables que reciben las terminales de un proyecto en `lado`. El de por omisión (`None`) no añade ninguna.
pub fn entorno(base: &Path, lado: Option<&Lado>) -> Vec<(String, String)> {
    let Some(lado) = lado else {
        return Vec::new();
    };
    let carpeta = carpeta(base, &lado.id);
    let ruta = |sub: &str| carpeta.join(sub).to_string_lossy().into_owned();
    vec![
        ("CLAUDE_CONFIG_DIR".to_owned(), ruta("claude")),
        ("CODEX_HOME".to_owned(), ruta("codex")),
    ]
}

/// El id de un lado nuevo que se llama `nombre`: sus letras y números ASCII en minúsculas, y un guion por cada tramo
/// de lo demás. Un nombre sin nada de eso (como «私») da «lado». Si ya hay uno con ese id: `-2`, `-3`…
pub fn nuevo_id(nombre: &str, lados: &Lados) -> LadoId {
    let palabras: Vec<String> = nombre
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let raiz = if palabras.is_empty() {
        "lado".to_owned()
    } else {
        palabras.join("-")
    };
    let libre = |id: &str| lados.otros.iter().all(|l| l.id.0 != id);
    if libre(&raiz) {
        return LadoId(raiz);
    }
    let mut n = 2;
    loop {
        let id = format!("{raiz}-{n}");
        if libre(&id) {
            return LadoId(id);
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una carpeta de estado temporal para una prueba.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-lados-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn personal() -> Lado {
        Lado {
            id: LadoId("personal".into()),
            nombre: "Personal".into(),
            kanji: '私',
        }
    }

    #[test]
    fn a_missing_file_reads_as_default() {
        let dir = scratch("sin-archivo");
        assert_eq!(leer(&dir), Lados::default());
    }

    #[test]
    fn the_default_side_keeps_an_empty_name() {
        let lados = Lados::default();
        assert_eq!(lados.version, VERSION);
        assert_eq!(lados.omision.nombre, "");
        assert_eq!(lados.omision.kanji, '公');
        assert!(lados.otros.is_empty());
    }

    #[test]
    fn lados_round_trip() {
        let dir = scratch("ida-y-vuelta");
        let lados = Lados {
            otros: vec![personal()],
            ..Lados::default()
        };
        guardar(&dir, &lados).unwrap();
        assert_eq!(leer(&dir), lados);
    }

    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("privado");
        guardar(&dir, &Lados::default()).unwrap();
        let modo = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(modo & 0o777, 0o600);
    }

    #[test]
    fn a_broken_file_reads_as_default() {
        let dir = scratch("roto");
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(leer(&dir), Lados::default());
    }

    #[test]
    fn another_version_reads_as_default() {
        let dir = scratch("otra-version");
        let lados = Lados {
            version: VERSION + 1,
            otros: vec![personal()],
            ..Lados::default()
        };
        std::fs::write(dir.join(FILE), serde_json::to_vec(&lados).unwrap()).unwrap();
        assert_eq!(leer(&dir), Lados::default());
    }

    #[test]
    fn buscar_finds_a_side_by_id() {
        let lados = Lados {
            otros: vec![personal()],
            ..Lados::default()
        };
        assert_eq!(lados.buscar(&LadoId("personal".into())), Some(&personal()));
        assert_eq!(lados.buscar(&LadoId("otro".into())), None);
    }

    #[test]
    fn default_side_has_no_env() {
        assert!(entorno(Path::new("/b"), None).is_empty());
    }

    #[test]
    fn another_side_points_both_tools() {
        let base = Path::new("/b/tsuba/lados");
        assert_eq!(carpeta(base, &personal().id), base.join("personal"));
        assert_eq!(
            entorno(base, Some(&personal())),
            vec![
                (
                    "CLAUDE_CONFIG_DIR".to_owned(),
                    "/b/tsuba/lados/personal/claude".to_owned()
                ),
                (
                    "CODEX_HOME".to_owned(),
                    "/b/tsuba/lados/personal/codex".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_relative_xdg_data_home_is_ignored() {
        assert_eq!(
            base(Some(OsStr::new("rel")), Some(OsStr::new("/h")), false),
            PathBuf::from("/h/.local/share/tsuba/lados")
        );
        assert_eq!(
            base(Some(OsStr::new("/x")), Some(OsStr::new("/h")), true),
            PathBuf::from("/x/tsuba-dev/lados")
        );
        assert_eq!(
            base(None, Some(OsStr::new("/h")), true),
            PathBuf::from("/h/.local/share/tsuba-dev/lados")
        );
    }

    #[test]
    fn ids_never_collide() {
        let mut lados = Lados {
            otros: vec![personal()],
            ..Lados::default()
        };
        assert_eq!(nuevo_id("Personal", &lados), LadoId("personal-2".into()));
        lados.otros.push(Lado {
            id: LadoId("personal-2".into()),
            nombre: "Personal".into(),
            kanji: '私',
        });
        assert_eq!(nuevo_id("Personal", &lados), LadoId("personal-3".into()));
        assert_eq!(nuevo_id("Mi Casa!", &lados), LadoId("mi-casa".into()));
    }

    #[test]
    fn a_name_without_ascii_gets_a_plain_id() {
        let mut lados = Lados::default();
        assert_eq!(nuevo_id("私", &lados), LadoId("lado".into()));
        lados.otros.push(Lado {
            id: LadoId("lado".into()),
            nombre: "私".into(),
            kanji: '私',
        });
        assert_eq!(nuevo_id("!!", &lados), LadoId("lado-2".into()));
    }
}
