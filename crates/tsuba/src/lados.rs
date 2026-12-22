//! Los lados: cada proyecto elige uno, y sus terminales abren Claude Code y Codex con la carpeta de cuentas de ese
//! lado. La lista se guarda en `<estado>/lados.json`; las carpetas de cada lado viven en `base` (`carpeta`).
//!
//! El lado por omisión no tiene carpeta propia: sus terminales no reciben variables (`entorno`), así que las
//! herramientas usan su carpeta de siempre. Tsuba nunca lee ni guarda una credencial: solo dice dónde buscarlas.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Codex ya está hecho (sus variables, carpetas y enlaces, y `cuenta_codex`), pero la interfaz no lo nombra hasta que
/// Javier lo pruebe: con `false`, ningún texto dice «Codex».
pub const MOSTRAR_CODEX: bool = false;

/// La versión del archivo: otra se ignora.
pub const VERSION: u32 = 1;
/// El archivo, en la carpeta de estado.
pub const FILE: &str = "lados.json";

/// Una de las herramientas con carpeta propia en cada lado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Herramienta {
    Claude,
    Codex,
}

impl Herramienta {
    /// Su carpeta dentro de la de un lado (`entorno`) y de sus respaldos.
    pub fn sub(self) -> &'static str {
        match self {
            Herramienta::Claude => "claude",
            Herramienta::Codex => "codex",
        }
    }

    /// Su nombre, que no se traduce.
    pub fn nombre(self) -> &'static str {
        match self {
            Herramienta::Claude => "Claude",
            Herramienta::Codex => "Codex",
        }
    }

    /// Lo que comparte con su carpeta de siempre.
    pub fn comparte(self) -> &'static [&'static str] {
        match self {
            Herramienta::Claude => &COMPARTE_CLAUDE,
            Herramienta::Codex => &COMPARTE_CODEX,
        }
    }
}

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
    /// El lado donde nacen los proyectos nuevos (Ajustes → Lados); `None` es el de por omisión. Un archivo de antes no
    /// lo trae. Uno que ya no está en `otros` también es el de por omisión (`nacen_en`).
    #[serde(default)]
    pub nacen: Option<LadoId>,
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
            nacen: None,
        }
    }
}

impl Lados {
    pub fn buscar(&self, id: &LadoId) -> Option<&Lado> {
        self.otros.iter().find(|l| &l.id == id)
    }

    /// Donde nacen los proyectos nuevos: el lado elegido si sigue en la lista; si no, el de por omisión (`None`).
    pub fn nacen_en(&self) -> Option<LadoId> {
        self.nacen
            .as_ref()
            .filter(|id| self.buscar(id).is_some())
            .cloned()
    }
}

/// La lista de `<state>/lados.json`. Sin archivo, uno roto o de otra versión: `Lados::default()`, y el que había se
/// guarda aparte (`apartar`), porque la siguiente escritura lo pisa. Un lado cuyo id no es `[a-z0-9-]+` (escrito a
/// mano, como `../x`) se quita: su carpeta saldría de `base`. Lee el disco: nunca en el hilo de la interfaz.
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
        Ok(mut lados) if lados.version == VERSION => {
            lados.otros.retain(|lado| {
                let seguro = id_seguro(&lado.id);
                if !seguro {
                    eprintln!(
                        "tsuba: {}: el lado con id {:?} no cabe en una carpeta propia: se ignora",
                        path.display(),
                        lado.id.0
                    );
                }
                seguro
            });
            lados
        }
        Ok(lados) => {
            eprintln!(
                "tsuba: {} es de la versión {} y no de la {VERSION}: se ignora",
                path.display(),
                lados.version
            );
            apartar(&path, &text);
            Lados::default()
        }
        Err(err) => {
            eprintln!(
                "tsuba: {} no se entiende ({err}): se ignora",
                path.display()
            );
            apartar(&path, &text);
            Lados::default()
        }
    }
}

/// Copia `text`, lo que había en `path` y no se pudo usar, a `<path>.roto-<segundos unix>` en la misma carpeta, 0600.
/// Una vez: si ya hay un respaldo con lo mismo, no hace otro. Si no se puede, lo dice en la consola.
fn apartar(path: &Path, text: &[u8]) {
    let (Some(dir), Some(nombre)) = (path.parent(), path.file_name()) else {
        return;
    };
    let prefijo = format!("{}.roto-", nombre.to_string_lossy());
    let ya_esta = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            e.file_name().to_string_lossy().starts_with(&prefijo)
                && std::fs::read(e.path()).is_ok_and(|viejo| viejo == text)
        });
    if ya_esta {
        return;
    }
    let segundos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Con `-2`, `-3`… si en ese segundo ya se guardó otro.
    let mut n = 1;
    let (respaldo, copia) = loop {
        let respaldo = match n {
            1 => dir.join(format!("{prefijo}{segundos}")),
            n => dir.join(format!("{prefijo}{segundos}-{n}")),
        };
        let abierto = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&respaldo);
        match abierto {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            abierto => break (respaldo, abierto.and_then(|mut file| file.write_all(text))),
        }
    };
    match copia {
        Ok(()) => eprintln!("tsuba: lo que había quedó en {}", respaldo.display()),
        Err(err) => eprintln!(
            "tsuba: no se pudo guardar aparte {} en {}: {err}",
            path.display(),
            respaldo.display()
        ),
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
/// de lo demás. Un nombre sin nada de eso (como «私») da «lado». Si ya hay uno con ese id, o su carpeta ya está en
/// `base` (la de un lado que se quitó, con su sesión y su `CLAUDE.md`): `-2`, `-3`… Lee el disco: nunca en el hilo de
/// la interfaz.
pub fn nuevo_id(nombre: &str, lados: &Lados, base: &Path) -> LadoId {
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
    let libre = |id: &str| {
        lados.otros.iter().all(|l| l.id.0 != id)
            && std::fs::symlink_metadata(base.join(id)).is_err()
    };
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

/// Lo que un lado comparte con la carpeta de Claude Code de siempre, enlazado. Las credenciales (`.claude.json`) y lo
/// que es de cada cuenta (`CLAUDE.md`, `remote-settings.json`) no están: cada lado tiene los suyos.
pub const COMPARTE_CLAUDE: [&str; 11] = [
    "settings.json",
    "skills",
    "plugins",
    "plugin-data",
    "agents",
    "commands",
    "projects",
    "themes",
    "statusline-command.sh",
    "history.jsonl",
    "file-history",
];
/// Lo que un lado comparte con la carpeta de Codex de siempre. `auth.json` y `AGENTS.md` no están.
pub const COMPARTE_CODEX: [&str; 4] = ["config.toml", "skills", "plugins", "hooks.json"];

/// Lo que en la carpeta de un lado es un archivo o carpeta de verdad en vez de un enlace: dejó de compartirse.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rotos {
    pub claude: Vec<String>,
    pub codex: Vec<String>,
}

/// Un id que cabe en una sola carpeta dentro de `base`: no vacío, solo `[a-z0-9-]`. Lo que escribe `nuevo_id`.
fn id_seguro(id: &LadoId) -> bool {
    !id.0.is_empty()
        && id
            .0
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Crea `dir` y las carpetas que le falten con permisos 0700. Una que ya existe se deja como está.
fn crear_privada(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// Enlaza en `destino` cada uno de `nombres` que haya en `origen`: crea `destino` (0700) si falta y, si un nombre no
/// está en él, el enlace a `origen/<nombre>`. Lo que ya está, enlace o no, se deja: nunca borra ni reemplaza nada.
/// Devuelve los nombres que en `destino` son un archivo o carpeta de verdad (los que dejaron de compartirse; ver
/// `reenlazar`). Primero intenta el enlace y, si ya hay algo, mira con `symlink_metadata`, sin seguir los enlaces: así
/// dos lecturas a la vez no chocan. Un `destino` que es un enlace, o que lleva a `origen`, es un error: se enlazaría
/// dentro de otra carpeta. Lee el disco: nunca en el hilo de la interfaz.
pub fn enlazar(origen: &Path, destino: &Path, nombres: &[&str]) -> io::Result<Vec<String>> {
    crear_privada(destino)?;
    if !std::fs::symlink_metadata(destino)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} no es una carpeta de verdad", destino.display()),
        ));
    }
    if std::fs::canonicalize(origen)
        .is_ok_and(|o| std::fs::canonicalize(destino).is_ok_and(|d| d == o))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} lleva a {}", destino.display(), origen.display()),
        ));
    }
    let mut rotos = Vec::new();
    for &nombre in nombres {
        let fuente = origen.join(nombre);
        match std::fs::symlink_metadata(&fuente) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
        let enlace = destino.join(nombre);
        match std::os::unix::fs::symlink(&fuente, &enlace) {
            Ok(()) => {}
            // Ya había algo: un enlace, aunque lo acabe de hacer otra lectura, se deja; lo demás dejó de compartirse.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                if !std::fs::symlink_metadata(&enlace)?.file_type().is_symlink() {
                    rotos.push(nombre.to_owned());
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(rotos)
}

/// Deja listas las carpetas `claude` y `codex` del lado `id` en `base`, con lo que se comparte enlazado a
/// `origen_claude` y `origen_codex` (`origenes`). Devuelve lo que dejó de compartirse en cada una. Un id que no es
/// `[a-z0-9-]+` es un error y no se crea nada: su carpeta saldría de `base`.
pub fn preparar(
    base: &Path,
    id: &LadoId,
    origen_claude: &Path,
    origen_codex: &Path,
) -> io::Result<Rotos> {
    if !id_seguro(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("el id {:?} no cabe en una carpeta propia", id.0),
        ));
    }
    let carpeta = carpeta(base, id);
    Ok(Rotos {
        claude: enlazar(origen_claude, &carpeta.join("claude"), &COMPARTE_CLAUDE)?,
        codex: enlazar(origen_codex, &carpeta.join("codex"), &COMPARTE_CODEX)?,
    })
}

/// La línea que lleva el `CLAUDE.md` de un lado recién creado: importa el de la carpeta de siempre (`origen_claude`),
/// así lo que hay ahí (como el bloque de Ryoku) también llega a sus sesiones y, si cambia, el cambio llega solo.
fn importar_claude_md(origen_claude: &Path) -> String {
    format!("@{}\n", origen_claude.join("CLAUDE.md").display())
}

/// Al crear un lado, después de `preparar`: escribe en su carpeta de Claude un `CLAUDE.md` que importa el de siempre
/// (`importar_claude_md`). Con `CLAUDE_CONFIG_DIR` puesto, Claude Code solo lee el de esa carpeta, y el `CLAUDE.md`
/// no se enlaza porque es de cada cuenta: así cada una puede añadir lo suyo debajo. Si ya hay uno, se deja como está.
/// Lee y escribe el disco: nunca en el hilo de la interfaz.
pub fn sembrar_claude_md(base: &Path, id: &LadoId, origen_claude: &Path) -> io::Result<()> {
    let destino = carpeta(base, id).join("claude").join("CLAUDE.md");
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&destino)
    {
        Ok(mut f) => f.write_all(importar_claude_md(origen_claude).as_bytes()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// Lo que se hace al conectar la app, en el hilo que lee `proyectos.json`: la lista de `<state>/lados.json` y, para
/// cada lado, sus carpetas con lo que se comparte enlazado (`preparar`). Un lado que no se puede preparar se dice en
/// la consola y se salta: sus terminales reciben sus variables igual. Lo que dejó de compartirse no se guarda; Ajustes
/// lo vuelve a mirar al mostrarse. Lee y escribe el disco: nunca en el hilo de la interfaz.
pub fn leer_y_preparar(
    state: &Path,
    base: &Path,
    origen_claude: &Path,
    origen_codex: &Path,
) -> Lados {
    let lados = leer(state);
    for lado in &lados.otros {
        if let Err(err) = preparar(base, &lado.id, origen_claude, origen_codex) {
            eprintln!(
                "tsuba: no se pudo preparar la carpeta del lado {:?}: {err}",
                lado.id.0
            );
        }
    }
    lados
}

/// Vuelve a compartir `nombre`: mueve `destino/<nombre>` a `respaldos/<nombre>.<segundos unix>` (con `-2`, `-3`… si
/// ya hay uno con ese nombre, para no pisarlo) y deja en su lugar el enlace a `origen/<nombre>`. Si no había nada,
/// solo enlaza. `respaldos` se crea (0700) si falta. Un `nombre` que no está en `COMPARTE_CLAUDE` ni en
/// `COMPARTE_CODEX` (como `.claude.json` o `auth.json`) es un error y no se mueve nada: las cuentas no se comparten.
pub fn reenlazar(origen: &Path, destino: &Path, nombre: &str, respaldos: &Path) -> io::Result<()> {
    if !COMPARTE_CLAUDE.contains(&nombre) && !COMPARTE_CODEX.contains(&nombre) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{nombre:?} no es de lo que se comparte"),
        ));
    }
    let enlace = destino.join(nombre);
    match std::fs::symlink_metadata(&enlace) {
        Ok(_) => {
            crear_privada(respaldos)?;
            let segundos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let raiz = format!("{nombre}.{segundos}");
            let mut respaldo = respaldos.join(&raiz);
            let mut n = 2;
            while std::fs::symlink_metadata(&respaldo).is_ok() {
                respaldo = respaldos.join(format!("{raiz}-{n}"));
                n += 1;
            }
            std::fs::rename(&enlace, &respaldo)?;
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    std::os::unix::fs::symlink(origen.join(nombre), &enlace)
}

/// Las carpetas del lado por omisión, de donde se enlaza lo que se comparte: `CLAUDE_CONFIG_DIR` o `~/.claude`, y
/// `CODEX_HOME` o `~/.codex`. Se leen una vez del entorno de la app; un valor vacío o relativo se ignora, como en
/// `base`.
pub fn origenes(
    claude_config_dir: Option<&OsStr>,
    codex_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> (PathBuf, PathBuf) {
    let home = PathBuf::from(home.unwrap_or_default());
    let o = |var: Option<&OsStr>, omision: &str| {
        var.map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(omision))
    };
    (o(claude_config_dir, ".claude"), o(codex_home, ".codex"))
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

    /// Una base de lados que no existe: ningún id choca con una carpeta.
    fn nada() -> PathBuf {
        std::env::temp_dir().join(format!("tsuba-lados-{}-no-existe", std::process::id()))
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

    /// Los respaldos de `lados.json` en `dir`, con lo que guardan y su modo.
    fn respaldos(dir: &Path) -> Vec<(String, u32)> {
        use std::os::unix::fs::PermissionsExt;
        let mut todos: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("lados.json.roto-")
            })
            .map(|e| {
                let modo = e.metadata().unwrap().permissions().mode() & 0o777;
                (std::fs::read_to_string(e.path()).unwrap(), modo)
            })
            .collect();
        todos.sort();
        todos
    }

    #[test]
    fn a_broken_file_is_kept_aside_once() {
        let dir = scratch("roto-respaldo");
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(leer(&dir), Lados::default());
        assert_eq!(respaldos(&dir), [("{".to_owned(), 0o600)]);
        // Leerlo otra vez no hace otro respaldo.
        assert_eq!(leer(&dir), Lados::default());
        assert_eq!(respaldos(&dir).len(), 1);
        // La siguiente escritura pisa `lados.json`, no el respaldo.
        guardar(&dir, &Lados::default()).unwrap();
        assert_eq!(respaldos(&dir), [("{".to_owned(), 0o600)]);
        // Uno de otra versión también se guarda aparte.
        let otra = serde_json::to_string(&Lados {
            version: VERSION + 1,
            ..Lados::default()
        })
        .unwrap();
        std::fs::write(dir.join(FILE), &otra).unwrap();
        assert_eq!(leer(&dir), Lados::default());
        assert_eq!(respaldos(&dir).len(), 2);
        assert!(respaldos(&dir).contains(&(otra, 0o600)));
    }

    #[test]
    fn a_file_from_before_nacen_still_loads() {
        // Un `lados.json` escrito antes de «Los proyectos nuevos nacen en»: se lee entero y nacen en el de por omisión.
        let dir = scratch("sin-nacen");
        std::fs::write(
            dir.join(FILE),
            r#"{"version":1,"omision":{"nombre":"","kanji":"公"},"otros":[{"id":"personal","nombre":"Personal","kanji":"私"}]}"#,
        )
        .unwrap();
        let lados = leer(&dir);
        assert_eq!(lados.otros, [personal()]);
        assert_eq!(lados.nacen, None);
        assert_eq!(lados.nacen_en(), None);
        assert!(respaldos(&dir).is_empty());
    }

    #[test]
    fn new_projects_are_born_only_in_a_side_that_exists() {
        let mut lados = Lados {
            otros: vec![personal()],
            nacen: Some(personal().id),
            ..Lados::default()
        };
        assert_eq!(lados.nacen_en(), Some(personal().id));
        // Uno que ya no está (o escrito a mano) es el de por omisión.
        for id in ["borrado", "", "../x"] {
            lados.nacen = Some(LadoId(id.into()));
            assert_eq!(lados.nacen_en(), None, "{id:?}");
        }
    }

    #[test]
    fn a_good_or_missing_file_is_not_kept_aside() {
        let dir = scratch("sin-respaldo");
        let _ = leer(&dir);
        guardar(&dir, &Lados::default()).unwrap();
        let _ = leer(&dir);
        assert!(respaldos(&dir).is_empty());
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
        assert_eq!(
            nuevo_id("Personal", &lados, &nada()),
            LadoId("personal-2".into())
        );
        lados.otros.push(Lado {
            id: LadoId("personal-2".into()),
            nombre: "Personal".into(),
            kanji: '私',
        });
        assert_eq!(
            nuevo_id("Personal", &lados, &nada()),
            LadoId("personal-3".into())
        );
        assert_eq!(
            nuevo_id("Mi Casa!", &lados, &nada()),
            LadoId("mi-casa".into())
        );
    }

    #[test]
    fn a_new_id_skips_a_folder_left_by_a_removed_side() {
        // «personal» se quitó, pero su carpeta (con su sesión y su CLAUDE.md) se quedó: el nuevo no la reusa.
        let base = scratch("carpeta-vieja");
        std::fs::create_dir_all(carpeta(&base, &personal().id).join("claude")).unwrap();
        assert_eq!(
            nuevo_id("Personal", &Lados::default(), &base),
            LadoId("personal-2".into())
        );
        std::fs::create_dir_all(base.join("personal-2")).unwrap();
        assert_eq!(
            nuevo_id("Personal", &Lados::default(), &base),
            LadoId("personal-3".into())
        );
        assert_eq!(
            nuevo_id("Casa", &Lados::default(), &base),
            LadoId("casa".into())
        );
    }

    #[test]
    fn a_name_without_ascii_gets_a_plain_id() {
        let mut lados = Lados::default();
        assert_eq!(nuevo_id("私", &lados, &nada()), LadoId("lado".into()));
        lados.otros.push(Lado {
            id: LadoId("lado".into()),
            nombre: "私".into(),
            kanji: '私',
        });
        assert_eq!(nuevo_id("!!", &lados, &nada()), LadoId("lado-2".into()));
    }

    #[test]
    fn an_unsafe_id_is_dropped() {
        let dir = scratch("id-peligroso");
        let raro = |id: &str| Lado {
            id: LadoId(id.into()),
            nombre: "Raro".into(),
            kanji: '外',
        };
        let lados = Lados {
            otros: vec![raro("../x"), personal(), raro("/etc"), raro("")],
            ..Lados::default()
        };
        std::fs::write(dir.join(FILE), serde_json::to_vec(&lados).unwrap()).unwrap();
        assert_eq!(leer(&dir).otros, vec![personal()]);
    }

    /// `origen` con `nombres` dentro: los que terminan en `/` son carpetas, los demás archivos con su nombre dentro.
    fn origen(dir: &Path, nombres: &[&str]) -> PathBuf {
        let origen = dir.join("origen");
        std::fs::create_dir_all(&origen).unwrap();
        for nombre in nombres {
            match nombre.strip_suffix('/') {
                Some(carpeta) => std::fs::create_dir_all(origen.join(carpeta)).unwrap(),
                None => std::fs::write(origen.join(nombre), nombre).unwrap(),
            }
        }
        origen
    }

    #[test]
    fn only_what_exists_is_linked() {
        let dir = scratch("solo-lo-que-hay");
        let origen = origen(&dir, &["settings.json", "skills/"]);
        let destino = dir.join("lado/claude");
        let rotos = enlazar(&origen, &destino, &COMPARTE_CLAUDE).unwrap();
        assert!(rotos.is_empty());
        for nombre in ["settings.json", "skills"] {
            assert_eq!(
                std::fs::read_link(destino.join(nombre)).unwrap(),
                origen.join(nombre)
            );
        }
        assert!(std::fs::symlink_metadata(destino.join("themes")).is_err());
    }

    #[test]
    fn an_existing_link_is_left_alone() {
        let dir = scratch("enlace-hecho");
        let origen = origen(&dir, &["settings.json"]);
        let destino = dir.join("lado/claude");
        std::fs::create_dir_all(&destino).unwrap();
        let otro = dir.join("otro.json");
        std::fs::write(&otro, "otro").unwrap();
        std::os::unix::fs::symlink(&otro, destino.join("settings.json")).unwrap();
        let antes = std::fs::symlink_metadata(destino.join("settings.json"))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let rotos = enlazar(&origen, &destino, &COMPARTE_CLAUDE).unwrap();
        assert!(rotos.is_empty());
        assert_eq!(
            std::fs::read_link(destino.join("settings.json")).unwrap(),
            otro
        );
        let despues = std::fs::symlink_metadata(destino.join("settings.json"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(antes, despues);
    }

    #[test]
    fn a_link_made_meanwhile_counts_as_linked() {
        // Dos lecturas de la sección a la vez (o la de conectar y la de Ajustes) enlazan la misma carpeta: el enlace que
        // hizo la otra no es un error ni deja de compartirse.
        let dir = scratch("enlace-a-la-vez");
        let nombres = COMPARTE_CLAUDE.map(|n| {
            if n.contains('.') {
                n.to_owned()
            } else {
                format!("{n}/")
            }
        });
        let nombres: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let origen = origen(&dir, &nombres);
        for vuelta in 0..40 {
            let destino = dir.join(format!("lado-{vuelta}/claude"));
            let salida = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                let hilos: Vec<_> = (0..8)
                    .map(|_| {
                        s.spawn(|| {
                            salida.wait();
                            enlazar(&origen, &destino, &COMPARTE_CLAUDE)
                        })
                    })
                    .collect();
                for hilo in hilos {
                    assert_eq!(hilo.join().unwrap().unwrap(), Vec::<String>::new());
                }
            });
        }
    }

    #[test]
    fn a_real_file_is_reported_not_replaced() {
        let dir = scratch("archivo-de-verdad");
        let origen = origen(&dir, &["settings.json", "skills/"]);
        let destino = dir.join("lado/claude");
        std::fs::create_dir_all(&destino).unwrap();
        std::fs::write(destino.join("settings.json"), "local").unwrap();
        let rotos = enlazar(&origen, &destino, &COMPARTE_CLAUDE).unwrap();
        assert_eq!(rotos, vec!["settings.json".to_owned()]);
        assert_eq!(
            std::fs::read_to_string(destino.join("settings.json")).unwrap(),
            "local"
        );
        assert!(
            !std::fs::symlink_metadata(destino.join("settings.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn the_folder_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("carpeta-privada");
        let origen = origen(&dir, &["config.toml"]);
        let destino = dir.join("lado/codex");
        enlazar(&origen, &destino, &COMPARTE_CODEX).unwrap();
        let modo = std::fs::metadata(&destino).unwrap().permissions().mode();
        assert_eq!(modo & 0o777, 0o700);
    }

    #[test]
    fn credentials_are_never_shared() {
        let dir = scratch("credenciales");
        let claude = dir.join("claude");
        let codex = dir.join("codex");
        for (carpeta, nombres) in [
            (
                &claude,
                &[
                    ".claude.json",
                    "CLAUDE.md",
                    "remote-settings.json",
                    "settings.json",
                ][..],
            ),
            (&codex, &["auth.json", "AGENTS.md", "config.toml"][..]),
        ] {
            std::fs::create_dir_all(carpeta).unwrap();
            for nombre in nombres {
                std::fs::write(carpeta.join(nombre), nombre).unwrap();
            }
        }
        let base = dir.join("lados");
        let id = personal().id;
        let rotos = preparar(&base, &id, &claude, &codex).unwrap();
        assert!(rotos.claude.is_empty() && rotos.codex.is_empty());
        let lado = carpeta(&base, &id);
        for nombre in [".claude.json", "CLAUDE.md", "remote-settings.json"] {
            assert!(std::fs::symlink_metadata(lado.join("claude").join(nombre)).is_err());
        }
        for nombre in ["auth.json", "AGENTS.md"] {
            assert!(std::fs::symlink_metadata(lado.join("codex").join(nombre)).is_err());
        }
        assert!(std::fs::read_link(lado.join("claude/settings.json")).is_ok());
        assert!(std::fs::read_link(lado.join("codex/config.toml")).is_ok());
    }

    #[test]
    fn relinking_backs_up_first() {
        let dir = scratch("reenlazar");
        let origen = origen(&dir, &["settings.json"]);
        let destino = dir.join("lado/claude");
        std::fs::create_dir_all(&destino).unwrap();
        std::fs::write(destino.join("settings.json"), "local").unwrap();
        let respaldos = dir.join("respaldos");
        reenlazar(&origen, &destino, "settings.json", &respaldos).unwrap();
        assert_eq!(
            std::fs::read_link(destino.join("settings.json")).unwrap(),
            origen.join("settings.json")
        );
        let guardados: Vec<_> = std::fs::read_dir(&respaldos)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(guardados.len(), 1);
        let nombre = guardados[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(nombre.starts_with("settings.json."), "{nombre}");
        assert_eq!(std::fs::read_to_string(&guardados[0]).unwrap(), "local");
    }

    #[test]
    fn relinking_twice_keeps_both_backups() {
        let dir = scratch("reenlazar-dos-veces");
        let origen = origen(&dir, &["settings.json"]);
        let destino = dir.join("lado/claude");
        let respaldos = dir.join("respaldos");
        std::fs::create_dir_all(&destino).unwrap();
        for texto in ["uno", "dos"] {
            std::fs::write(destino.join("settings.json"), texto).unwrap();
            // Se quita el enlace para que la siguiente vuelta encuentre otro archivo de verdad, en el mismo segundo.
            reenlazar(&origen, &destino, "settings.json", &respaldos).unwrap();
            std::fs::remove_file(destino.join("settings.json")).unwrap();
        }
        let mut textos: Vec<String> = std::fs::read_dir(&respaldos)
            .unwrap()
            .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
            .collect();
        textos.sort();
        assert_eq!(textos, vec!["dos".to_owned(), "uno".to_owned()]);
    }

    #[test]
    fn origins_follow_the_app_env() {
        let home = Some(OsStr::new("/h"));
        assert_eq!(
            origenes(None, None, home),
            (PathBuf::from("/h/.claude"), PathBuf::from("/h/.codex"))
        );
        assert_eq!(
            origenes(Some(OsStr::new("/c")), Some(OsStr::new("/x")), home),
            (PathBuf::from("/c"), PathBuf::from("/x"))
        );
        assert_eq!(
            origenes(Some(OsStr::new("")), Some(OsStr::new("rel")), home),
            (PathBuf::from("/h/.claude"), PathBuf::from("/h/.codex"))
        );
    }

    #[test]
    fn relinking_refuses_an_account_file() {
        let dir = scratch("reenlazar-cuenta");
        let origen = origen(&dir, &[".claude.json", "auth.json"]);
        let destino = dir.join("lado/claude");
        std::fs::create_dir_all(&destino).unwrap();
        let respaldos = dir.join("respaldos");
        for nombre in [".claude.json", "auth.json", "../settings.json"] {
            std::fs::write(destino.join(nombre.trim_start_matches("../")), "cuenta").ok();
            let err = reenlazar(&origen, &destino, nombre, &respaldos).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{nombre}");
        }
        for nombre in [".claude.json", "auth.json"] {
            let meta = std::fs::symlink_metadata(destino.join(nombre)).unwrap();
            assert!(meta.file_type().is_file(), "{nombre}");
            assert_eq!(
                std::fs::read_to_string(destino.join(nombre)).unwrap(),
                "cuenta"
            );
        }
        assert!(std::fs::symlink_metadata(&respaldos).is_err());
    }

    #[test]
    fn a_side_folder_that_is_a_link_is_refused() {
        let dir = scratch("carpeta-enlazada");
        let origen = origen(&dir, &["settings.json"]);
        let otra = dir.join("otra");
        std::fs::create_dir_all(&otra).unwrap();
        std::fs::create_dir_all(dir.join("lado")).unwrap();
        // La carpeta del lado es un enlace a otra carpeta: no se trabaja dentro de ella.
        let destino = dir.join("lado/claude");
        std::os::unix::fs::symlink(&otra, &destino).unwrap();
        assert!(enlazar(&origen, &destino, &COMPARTE_CLAUDE).is_err());
        assert!(std::fs::symlink_metadata(otra.join("settings.json")).is_err());
        // Un padre enlazado que hace que la carpeta del lado sea el origen mismo.
        let base = dir.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::os::unix::fs::symlink(&dir, base.join("personal")).unwrap();
        std::fs::rename(&origen, dir.join("claude")).unwrap();
        let claude = dir.join("claude");
        let codex = dir.join("codex");
        assert!(preparar(&base, &personal().id, &claude, &codex).is_err());
        assert!(
            std::fs::symlink_metadata(claude.join("settings.json"))
                .unwrap()
                .file_type()
                .is_file()
        );
    }

    #[test]
    fn preparing_an_unsafe_id_is_refused() {
        let dir = scratch("preparar-id-peligroso");
        let claude = origen(&dir, &["settings.json"]);
        let base = dir.join("base");
        for id in ["../x", "/etc", ""] {
            let err = preparar(&base, &LadoId(id.into()), &claude, &claude).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{id:?}");
        }
        assert!(std::fs::symlink_metadata(dir.join("x")).is_err());
        assert!(std::fs::symlink_metadata(&base).is_err());
    }
    #[test]
    fn connecting_reads_the_sides_and_prepares_them() {
        // Al conectar, en el hilo que lee `proyectos.json`: la lista y las carpetas de cada lado, con sus enlaces.
        let dir = scratch("al-conectar");
        let claude = origen(&dir, &["settings.json"]);
        let codex = dir.join("codex");
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::write(codex.join("config.toml"), "").unwrap();
        let base = dir.join("base");
        let mut lados = Lados::default();
        lados.otros.push(personal());
        guardar(&dir, &lados).unwrap();
        assert_eq!(leer_y_preparar(&dir, &base, &claude, &codex), lados);
        assert_eq!(
            std::fs::read_link(base.join("personal/claude/settings.json")).unwrap(),
            claude.join("settings.json")
        );
        assert_eq!(
            std::fs::read_link(base.join("personal/codex/config.toml")).unwrap(),
            codex.join("config.toml")
        );
    }

    #[test]
    fn a_new_side_imports_the_usual_claude_md_once() {
        let dir = scratch("sembrar-claude-md");
        let claude = origen(&dir, &["settings.json"]);
        let base = dir.join("base");
        let id = personal().id;
        preparar(&base, &id, &claude, &claude).unwrap();
        sembrar_claude_md(&base, &id, &claude).unwrap();
        let destino = base.join("personal/claude/CLAUDE.md");
        assert_eq!(
            std::fs::read_to_string(&destino).unwrap(),
            format!("@{}/CLAUDE.md\n", claude.display())
        );
        let meta = std::fs::symlink_metadata(&destino).unwrap();
        assert!(meta.file_type().is_file());
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777,
            0o600
        );
        // Lo que la cuenta ya escribió no se pisa.
        std::fs::write(&destino, "mío\n").unwrap();
        sembrar_claude_md(&base, &id, &claude).unwrap();
        assert_eq!(std::fs::read_to_string(&destino).unwrap(), "mío\n");
    }

    #[test]
    fn a_side_that_cannot_be_prepared_does_not_stop_the_others() {
        // Un lado cuya carpeta no se puede hacer (aquí, un archivo en su lugar) se salta; el siguiente sí se prepara.
        let dir = scratch("al-conectar-roto");
        let claude = origen(&dir, &["settings.json"]);
        let base = dir.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("roto"), "").unwrap();
        let mut lados = Lados::default();
        lados.otros.push(Lado {
            id: LadoId("roto".into()),
            nombre: "Roto".into(),
            kanji: '壊',
        });
        lados.otros.push(personal());
        guardar(&dir, &lados).unwrap();
        assert_eq!(leer_y_preparar(&dir, &base, &claude, &claude), lados);
        assert!(base.join("roto").is_file());
        assert!(
            std::fs::symlink_metadata(base.join("personal/claude/settings.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}
