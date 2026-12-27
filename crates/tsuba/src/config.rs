//! La configuración del usuario: `~/.config/tsuba/tsuba.toml`.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use iced::futures::channel::oneshot;
use serde::{Deserialize, Deserializer};
use toml_edit::{DocumentMut, Item, Table, TomlError, Value};

use crate::plugins::{PluginCfg, default_plugins};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub font: FontConfig,
    pub plugins: PluginsConfig,
    pub look: LookConfig,
    pub avisos: AvisosConfig,
    pub cajon: CajonConfig,
}

/// `[cajon]`: el cajón de proyectos.
///
/// ```toml
/// [cajon]
/// vim = true
/// pestanas = true
/// ```
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CajonConfig {
    /// Si abre en modo vista, con las teclas de vim (`cajon::Cajon::vista`), y no escribiendo en su buscador.
    pub vim: bool,
    /// Si bajo cada proyecto abierto van sus pestañas y no sus worktrees, que siguen en «Worktrees del proyecto».
    pub pestanas: bool,
}

/// `[plugins]`: los que arrancan con la app.
///
/// ```toml
/// [plugins]
/// list = [{ name = "agentes", command = "tsuba-agentes", args = [] }]
/// ```
///
/// Sin `list`, los de fábrica (`default_plugins`); con una lista vacía, ninguno.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginsConfig {
    pub list: Option<Vec<PluginCfg>>,
}

impl PluginsConfig {
    /// Los plugins que arrancan.
    pub fn to_start(&self) -> Vec<PluginCfg> {
        self.list.clone().unwrap_or_else(default_plugins)
    }
}

/// `[avisos]`: los avisos flotantes de los agentes.
///
/// ```toml
/// [avisos]
/// mostrar = true
/// sonido = true
/// esperar = 60
/// escritorio = false
/// ```
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AvisosConfig {
    /// Si se muestran. Apagados, cada pregunta vuelve a la terminal.
    pub mostrar: bool,
    /// Si suenan al llegar.
    pub sonido: bool,
    /// Los segundos que un permiso o una pregunta esperan en su aviso; luego vuelven a la terminal y el aviso se queda
    /// como recordatorio. El hook de `tsuba-agentes` lee el mismo.
    #[serde(deserialize_with = "any_number")]
    pub esperar: f32,
    /// En Linux: van como notificaciones del escritorio, con su aspecto, en vez de en la ventana de Tsuba
    /// (`avisos/escritorio.rs`).
    pub escritorio: bool,
}

impl AvisosConfig {
    /// `esperar`, como duración.
    pub fn espera(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f32(self.esperar)
    }
}

impl Default for AvisosConfig {
    fn default() -> Self {
        AvisosConfig {
            mostrar: true,
            sonido: true,
            esperar: tsuba_plugin::ESPERAR,
            escritorio: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontConfig {
    pub family: Option<String>,
    pub size: f32,
}

impl Default for FontConfig {
    fn default() -> Self {
        FontConfig {
            family: None,
            size: 13.5,
        }
    }
}

/// `[look]`: cómo se ve el marco.
///
/// ```toml
/// [look]
/// opacity = 0.86
/// blur = 1.0
/// reduce_motion = false
/// theme = "aztlan"
/// ```
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookConfig {
    /// La opacidad de la placa, y de los fondos de celda que van sobre ella.
    #[serde(deserialize_with = "any_number")]
    pub opacity: f32,
    /// El desenfoque de lo que se ve detrás, en la Mac: de nada (0) al de fábrica (1).
    #[serde(deserialize_with = "any_number")]
    pub blur: f32,
    /// «Reducir movimiento» (G9): las hojas solo se funden y el esqueleto no late. Es el de Linux; en la Mac manda el
    /// del sistema, y este, si está, también lo prende.
    pub reduce_motion: bool,
    /// El tema, por su nombre (`temas::lista`); sin él, hueso. Uno que no es texto queda vacío, que no es el nombre de
    /// ninguno: `App` pone hueso y avisa.
    #[serde(deserialize_with = "any_name")]
    pub theme: Option<String>,
}

impl Default for LookConfig {
    fn default() -> Self {
        LookConfig {
            opacity: 0.86,
            blur: 1.0,
            reduce_motion: false,
            theme: None,
        }
    }
}

/// Opacidades aceptadas. Abajo del 55 % el texto ya no contrasta con lo que se ve detrás.
pub const OPACITY_RANGE: std::ops::RangeInclusive<f32> = 0.55..=1.0;
/// Desenfoques aceptados.
pub const BLUR_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;

/// Un número de cualquier tipo; lo que no es número queda en NaN, que ningún rango acepta. Así un `opacity = "0.6"`
/// no tira el archivo entero: `load` lo cambia por el de fábrica y avisa.
fn any_number<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(match toml::Value::deserialize(d)? {
        toml::Value::Float(f) => f as f32,
        toml::Value::Integer(i) => i as f32,
        _ => f32::NAN,
    })
}

/// Un texto; lo que no lo es queda vacío. Por lo mismo que `any_number`.
fn any_name<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Some(match toml::Value::deserialize(d)? {
        toml::Value::String(name) => name,
        _ => String::new(),
    }))
}

/// Lo que se guarda en `tsuba.toml`.
#[derive(Clone, Debug, PartialEq)]
pub enum Cambio {
    /// `[look] theme`.
    Tema(String),
    /// `[look] opacity`.
    Opacidad(f32),
    /// `[look] blur`.
    Desenfoque(f32),
    /// `[font]`. Sin `family`, esa clave se queda como esté: puede pedir una que no está en esta máquina.
    Fuente { family: Option<String>, size: f32 },
}

/// Guarda `cambio` en el `tsuba.toml` de `path`, que puede estar escrito a mano: solo cambia esas claves, y los
/// comentarios, el orden y lo que no conoce se quedan. Sin archivo, lo crea. Uno que no se entiende no se toca, y un
/// número fuera de rango no se guarda: `load` rechazaría el archivo. Espera al disco: la app guarda con `Escritor`.
pub fn guardar(path: &Path, cambio: Cambio) -> io::Result<()> {
    let fuera = match cambio {
        Cambio::Opacidad(opacity) if !OPACITY_RANGE.contains(&opacity) => Some(opacity),
        Cambio::Desenfoque(blur) if !BLUR_RANGE.contains(&blur) => Some(blur),
        Cambio::Fuente { size, .. } if !SIZE_RANGE.contains(&size) => Some(size),
        _ => None,
    };
    if let Some(x) = fuera {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{x} fuera de rango"),
        ));
    }
    let no_se_edita = |err: String| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {err}", path.display()),
        )
    };
    let texto = match fs::read_to_string(path) {
        Ok(texto) => texto,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let mut doc: DocumentMut = texto
        .parse()
        .map_err(|err: TomlError| no_se_edita(err.to_string()))?;
    let claves: Vec<(&str, &str, Value)> = match cambio {
        Cambio::Tema(nombre) => vec![("look", "theme", nombre.into())],
        Cambio::Opacidad(opacity) => vec![("look", "opacity", redondo(opacity).into())],
        Cambio::Desenfoque(blur) => vec![("look", "blur", redondo(blur).into())],
        Cambio::Fuente { family, size } => family
            .map(|family| ("font", "family", family.into()))
            .into_iter()
            .chain([("font", "size", redondo(size).into())])
            .collect(),
    };
    for (tabla, clave, valor) in claves {
        poner(&mut doc, tabla, clave, valor).map_err(no_se_edita)?;
    }
    escribir(&destino(path), &doc.to_string())
}

/// `x` con dos decimales: un `f32` pasado a `f64` tal cual se escribe 0.8600000143051147.
fn redondo(x: f32) -> f64 {
    (f64::from(x) * 100.0).round() / 100.0
}

/// Pone `valor` en `clave` de `[tabla]`, que también puede estar en línea (`tabla = { … }`).
fn poner(doc: &mut DocumentMut, tabla: &str, clave: &str, valor: Value) -> Result<(), String> {
    if !doc.contains_key(tabla) {
        // Los comentarios del final del archivo se quedan arriba de la tabla nueva.
        let mut antes = doc.trailing().as_str().unwrap_or_default().to_owned();
        if !antes.is_empty() && !antes.ends_with('\n') {
            antes.push('\n');
        }
        if !antes.is_empty() || !doc.is_empty() {
            antes.push('\n');
        }
        let mut nueva = Table::new();
        nueva.decor_mut().set_prefix(antes);
        // Al final, también si el archivo trae las tablas en desorden.
        nueva.set_position(Some(isize::MAX));
        doc.set_trailing("");
        doc.insert(tabla, Item::Table(nueva));
    }
    let en = doc[tabla]
        .as_table_like_mut()
        .ok_or_else(|| format!("«{tabla}» no es una tabla"))?;
    // `insert` sobre una clave que ya está le borra los comentarios.
    match en.get_mut(clave).and_then(Item::as_value_mut) {
        Some(viejo) => {
            let decor = viejo.decor().clone();
            *viejo = valor;
            *viejo.decor_mut() = decor;
        }
        None => {
            en.insert(clave, Item::Value(valor));
        }
    }
    Ok(())
}

/// El archivo al que lleva `path`, si es un enlace (los «dotfiles»), aunque todavía no exista. Un enlace que da vueltas
/// no llega aquí: leerlo ya falló.
fn destino(path: &Path) -> PathBuf {
    let mut path = path.to_owned();
    while let Ok(a) = fs::read_link(&path) {
        path = path.parent().unwrap_or(Path::new("")).join(a);
    }
    path
}

/// Escribe junto, lo baja al disco y luego renombra (como `acomodo::escribir`), con los permisos que tenía el archivo.
fn escribir(path: &Path, texto: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let escrito = || {
        let mut file = fs::File::create(&tmp)?;
        if let Ok(antes) = fs::metadata(path) {
            file.set_permissions(antes.permissions())?;
        }
        file.write_all(texto.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    };
    escrito().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Un cambio por guardar y a quién se le dice cómo quedó.
type Orden = (Cambio, oneshot::Sender<Result<(), String>>);

/// El hilo que guarda en `tsuba.toml`, de uno en uno y en el orden en que se le pide. Al soltarlo termina lo que le
/// falta.
pub struct Escritor {
    ordenes: Sender<Orden>,
    hecho: Receiver<()>,
}

impl Escritor {
    pub fn nuevo(path: PathBuf) -> Escritor {
        let (ordenes, rx) = mpsc::channel::<Orden>();
        let (hecho_tx, hecho) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("tsuba-config".into())
            .spawn(move || {
                for (cambio, avisa) in rx {
                    let quedo = guardar(&path, cambio).map_err(|err| err.to_string());
                    if let Err(err) = &quedo {
                        eprintln!("tsuba: no se pudo guardar {}: {err}", path.display());
                    }
                    let _ = avisa.send(quedo);
                }
                let _ = hecho_tx.send(());
            });
        if let Err(err) = started {
            eprintln!("tsuba: lo que se elija en Ajustes no se guardará: {err}");
        }
        Escritor { ordenes, hecho }
    }

    /// Manda a guardar `cambio`. No espera; lo que devuelve dice cómo quedó.
    pub fn guardar(&self, cambio: Cambio) -> oneshot::Receiver<Result<(), String>> {
        let (avisa, quedo) = oneshot::channel();
        let _ = self.ordenes.send((cambio, avisa));
        quedo
    }

    /// Al salir. No espera; lo que devuelve avisa cuando quedó escrito todo lo que se pidió.
    pub fn terminar(self) -> Receiver<()> {
        self.hecho
    }

    /// Uno que no escribe: lo que se le pide y con qué decir que ya terminó.
    #[cfg(test)]
    pub fn de_prueba() -> (Escritor, Receiver<Orden>, Sender<()>) {
        let (ordenes, rx) = mpsc::channel();
        let (hecho_tx, hecho) = mpsc::channel();
        (Escritor { ordenes, hecho }, rx, hecho_tx)
    }
}

/// Tamaños de fuente aceptados, en puntos. Fuera de este rango la rejilla queda ilegible o con muy pocas celdas.
pub const SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=72.0;

/// `$XDG_CONFIG_HOME/tsuba/tsuba.toml`, o `~/.config/tsuba/tsuba.toml` (`config_dir`).
pub fn config_path() -> PathBuf {
    config_dir().join("tsuba.toml")
}

/// La carpeta de configuración de Tsuba: la de `tsuba.toml` y la de los temas de la persona.
pub fn config_dir() -> PathBuf {
    config_dir_de(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// `$XDG_CONFIG_HOME/tsuba`, o `~/.config/tsuba` si la variable no está o no es una ruta absoluta (así lo pide la
/// especificación de XDG).
pub fn config_dir_de(xdg: Option<&OsStr>, home: Option<&OsStr>) -> PathBuf {
    let base = xdg
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".config"));
    base.join("tsuba")
}

/// La carpeta de estado de Tsuba, la de esta build (`tsuba_sesion::state_dir`): `$XDG_STATE_HOME/tsuba` o
/// `~/.local/state/tsuba`, y `tsuba-dev` en las de desarrollo. Una sola para el socket de `tsuba-sesion`, el
/// `TSUBA_STATE_DIR` de cada panel y el `hello` de los plugins. Solo la calcula: no la crea.
pub fn state_dir() -> PathBuf {
    tsuba_sesion::state_dir(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
        cfg!(debug_assertions),
    )
}

/// Lee la configuración. Un archivo que no existe es la configuración de fábrica; uno que no se puede leer o que
/// trae algo inválido es un error con el motivo. Una opacidad, un desenfoque o un `esperar` que no sirven no tiran lo
/// demás: vuelven a los de fábrica y salen como aviso, el segundo valor.
pub fn load(path: &Path) -> Result<(Config, Option<String>), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Config::default(), None));
        }
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let mut config: Config =
        toml::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let size = config.font.size;
    if !SIZE_RANGE.contains(&size) {
        return Err(format!(
            "{}: font.size = {size} fuera de rango ({} a {})",
            path.display(),
            SIZE_RANGE.start(),
            SIZE_RANGE.end()
        ));
    }
    // El nombre va en la ruta de su registro (`plugins/<nombre>.log`): sin barras ni puntos.
    for p in config.plugins.list.iter().flatten() {
        let fine = !p.name.is_empty()
            && p.name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !fine {
            return Err(format!(
                "{}: plugins: el nombre «{}» solo puede llevar letras, números, «-» y «_»",
                path.display(),
                p.name
            ));
        }
    }
    let (fabrica, avisos) = (LookConfig::default(), AvisosConfig::default());
    let mut warnings = Vec::new();
    for (clave, valor, rango, de_fabrica) in [
        (
            "look.opacity",
            &mut config.look.opacity,
            OPACITY_RANGE,
            fabrica.opacity,
        ),
        ("look.blur", &mut config.look.blur, BLUR_RANGE, fabrica.blur),
        (
            "avisos.esperar",
            &mut config.avisos.esperar,
            tsuba_plugin::ESPERAR_RANGO,
            avisos.esperar,
        ),
    ] {
        if !rango.contains(valor) {
            *valor = de_fabrica;
            warnings.push(format!(
                "{}: {clave} no es un número de {} a {} · uso {de_fabrica}",
                path.display(),
                rango.start(),
                rango.end(),
            ));
        }
    }
    let warning = (!warnings.is_empty()).then(|| warnings.join(" · "));
    Ok((config, warning))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Como `load_text`, sin el aviso.
    fn parse(text: &str) -> Result<Config, String> {
        load_text(text).map(|(config, _)| config)
    }

    /// Escribe `text` en un archivo temporal propio (las pruebas corren en paralelo) y lo carga.
    fn load_text(text: &str) -> Result<(Config, Option<String>), String> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tsuba-config-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tsuba.toml");
        std::fs::write(&path, text).unwrap();
        let config = load(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        config
    }

    #[test]
    fn config_defaults_when_missing() {
        assert_eq!(load(Path::new("/no/existe")).unwrap().0.font.size, 13.5);
        assert_eq!(
            load(Path::new("/no/existe")).unwrap(),
            (Config::default(), None)
        );
    }

    #[test]
    fn config_reads_font() {
        let config = parse("[font]\nfamily = \"JetBrains Mono\"\nsize = 15").unwrap();
        assert_eq!(
            config.font,
            FontConfig {
                family: Some("JetBrains Mono".into()),
                size: 15.0
            }
        );
    }

    #[test]
    fn config_rejects_bad_size() {
        for text in [
            "[font]\nsize = 0",
            "[font]\nsize = 200",
            "[font]\nsize = nan",
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains("size"), "{text:?}: {err}");
        }
    }

    #[test]
    fn look_opacity_reads() {
        let (config, warning) = load_text("[look]\nopacity = 0.6").unwrap();
        assert_eq!(config.look.opacity, 0.6);
        assert_eq!(warning, None);
    }

    #[test]
    fn blur_reads_and_falls_back() {
        assert_eq!(load_text("").unwrap().0.look.blur, 1.0);
        let (config, aviso) = load_text("[look]\nblur = 0").unwrap();
        assert_eq!((config.look.blur, aviso), (0.0, None));
        for blur in ["1.5", "-0.1", "\"mucho\""] {
            let (config, aviso) =
                load_text(&format!("[look]\nopacity = 0.6\nblur = {blur}")).unwrap();
            assert_eq!(
                (config.look.blur, config.look.opacity),
                (1.0, 0.6),
                "{blur}"
            );
            assert!(aviso.unwrap().contains("look.blur"), "{blur}");
        }
        // Si fallan las dos, se dicen las dos.
        let aviso = load_text("[look]\nopacity = 2\nblur = 2")
            .unwrap()
            .1
            .unwrap();
        assert!(aviso.contains("look.opacity") && aviso.contains("look.blur"));
    }

    #[test]
    fn opacity_out_of_range_falls_back() {
        for opacity in ["2.0", "0.1", "\"0.6\""] {
            let text = format!("[font]\nsize = 15\n[look]\nopacity = {opacity}");
            let (config, warning) = load_text(&text).unwrap();
            assert_eq!(config.look.opacity, 0.86, "{opacity}");
            let warning = warning.unwrap_or_default();
            assert!(warning.contains("opacity"), "{opacity}: {warning}");
            // Lo demás del archivo se respeta: solo la opacidad vuelve a la de fábrica.
            assert_eq!(config.font.size, 15.0, "{opacity}");
        }
    }

    #[test]
    fn no_look_section_is_the_default() {
        let (config, warning) = load_text("[font]\nsize = 15").unwrap();
        assert_eq!(config.look.opacity, 0.86);
        assert_eq!(config.look, LookConfig::default());
        assert_eq!(warning, None);
        assert!(
            parse("[look]\nopacidad = 0.6").is_err(),
            "un campo que no existe"
        );
    }

    #[test]
    fn look_reduce_motion_reads() {
        assert!(
            !Config::default().look.reduce_motion,
            "por omisión, se mueve"
        );
        let (config, warning) = load_text("[look]\nreduce_motion = true").unwrap();
        assert!(config.look.reduce_motion);
        assert_eq!(config.look.opacity, 0.86);
        assert_eq!(warning, None);
        assert!(parse("[look]\nreduce_motion = \"sí\"").is_err());
        // Una opacidad que no sirve vuelve a la de fábrica sin apagarlo.
        let (config, _) = load_text("[look]\nopacity = 2.0\nreduce_motion = true").unwrap();
        assert!(config.look.reduce_motion);
    }

    #[test]
    fn look_theme_reads() {
        let (config, warning) = load_text("[look]\ntheme = \"aztlan\"").unwrap();
        assert_eq!(config.look.theme.as_deref(), Some("aztlan"));
        assert_eq!(warning, None);
        assert_eq!(parse("[look]").unwrap().look.theme, None);
        // Uno que no es texto no tira lo demás del archivo.
        for theme in ["5", "true", "[\"aztlan\"]", "{ name = \"aztlan\" }"] {
            let config = parse(&format!("[font]\nsize = 15\n[look]\ntheme = {theme}")).unwrap();
            assert_eq!(config.look.theme.as_deref(), Some(""), "{theme}");
            assert_eq!(config.font.size, 15.0, "{theme}");
        }
    }

    /// Una carpeta temporal propia.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-guardar-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `tsuba.toml` con `antes`, después de `cambio`. En la carpeta no queda nada más.
    fn tras(name: &str, antes: &str, cambio: Cambio) -> io::Result<String> {
        let dir = scratch(name);
        let path = dir.join("tsuba.toml");
        fs::write(&path, antes).unwrap();
        let guardado = guardar(&path, cambio);
        let texto = fs::read_to_string(&path).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "sobró un archivo");
        fs::remove_dir_all(&dir).unwrap();
        if guardado.is_err() {
            assert_eq!(texto, antes, "con error no se toca");
        }
        guardado.map(|()| texto)
    }

    fn aztlan() -> Cambio {
        Cambio::Tema("aztlan".into())
    }

    fn fuente() -> Cambio {
        Cambio::Fuente {
            family: Some("Iosevka".into()),
            size: 14.1,
        }
    }

    #[test]
    fn saving_keeps_comments() {
        let antes = "\
# Mi Tsuba

[plugins] # los míos
list = [] # ninguno

# Cómo se ve.
[look]
  # el de la oficina
  theme   =   \"placa\"   # antes: hueso
otra = 1
opacity = 0.9

[font]
size = 15
# fin
";
        assert_eq!(
            tras("comentarios", antes, aztlan()).unwrap(),
            antes.replace("\"placa\"", "\"aztlan\"")
        );
        // Una clave que no estaba entra en su tabla, después de las que hay.
        assert_eq!(
            tras("clave-nueva", antes, fuente()).unwrap(),
            antes.replace("size = 15\n", "size = 14.1\nfamily = \"Iosevka\"\n")
        );
    }

    #[test]
    fn saving_adds_the_missing_table_at_the_end() {
        // Los comentarios del final siguen donde estaban.
        for antes in [
            "[font]\nsize = 15\n\n# [look]\n# opacity = 0.9\n",
            "# Mi Tsuba\n",
            "# Sin salto al final",
            "[a]\n[b]\n[a.c]\nx = 1",
        ] {
            let salto = if antes.ends_with('\n') { "" } else { "\n" };
            assert_eq!(
                tras("tabla-nueva", antes, aztlan()).unwrap(),
                format!("{antes}{salto}\n[look]\ntheme = \"aztlan\"\n")
            );
        }
    }

    #[test]
    fn saving_a_size_leaves_the_family_alone() {
        let tamano = Cambio::Fuente {
            family: None,
            size: 15.0,
        };
        for (antes, despues) in [
            (
                "[font]\nfamily = \"JetBrains Mono\" # la de casa\nsize = 13\n",
                "[font]\nfamily = \"JetBrains Mono\" # la de casa\nsize = 15.0\n",
            ),
            ("", "[font]\nsize = 15.0\n"),
        ] {
            assert_eq!(tras("solo-tamano", antes, tamano.clone()).unwrap(), despues);
        }
    }

    #[test]
    fn saving_creates_the_file_and_its_folder() {
        let dir = scratch("nuevo");
        let path = dir.join("tsuba/tsuba.toml");
        guardar(&path, aztlan()).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[look]\ntheme = \"aztlan\"\n"
        );
        guardar(&path, fuente()).unwrap();
        let (config, warning) = load(&path).unwrap();
        assert_eq!(warning, None);
        assert_eq!(config.look.theme.as_deref(), Some("aztlan"));
        assert_eq!(config.font.family.as_deref(), Some("Iosevka"));
        assert_eq!(config.font.size, 14.1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_leaves_a_file_it_cannot_edit_alone() {
        for antes in [
            "[look\ntheme = \"placa\" # a medias",
            "look = 5",
            "[[look]]\ntheme = \"placa\"",
        ] {
            let err = tras("ilegible", antes, aztlan()).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{antes:?}");
            assert!(err.to_string().contains("tsuba.toml"), "{err}");
        }
        // Con `font` igual.
        assert!(tras("ilegible", "font = \"Iosevka\"", fuente()).is_err());
    }

    #[test]
    fn saving_out_of_range_leaves_the_file_alone() {
        // `load` rechazaría el archivo entero por un tamaño fuera de rango.
        let antes = "[look]\nopacity = 0.9\n";
        let tamano = |size| Cambio::Fuente {
            family: Some("Iosevka".into()),
            size,
        };
        for cambio in [
            tamano(5.9),
            tamano(72.1),
            tamano(f32::NAN),
            Cambio::Opacidad(0.54),
            Cambio::Opacidad(1.1),
            Cambio::Opacidad(f32::NAN),
            Cambio::Desenfoque(1.1),
            Cambio::Desenfoque(f32::NAN),
        ] {
            let err = tras("fuera-de-rango", antes, cambio.clone()).expect_err("fuera de rango");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{cambio:?}");
        }
        // Los extremos sí se guardan.
        for cambio in [
            tamano(6.0),
            tamano(72.0),
            Cambio::Opacidad(0.55),
            Cambio::Opacidad(1.0),
            Cambio::Desenfoque(0.0),
        ] {
            assert!(
                tras("en-rango", antes, cambio.clone()).is_ok(),
                "{cambio:?}"
            );
        }
    }

    #[test]
    fn saving_follows_a_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = scratch("enlace");
        fs::create_dir_all(dir.join("dotfiles")).unwrap();
        fs::create_dir_all(dir.join("config")).unwrap();
        let real = dir.join("dotfiles/tsuba.toml");
        let path = dir.join("config/tsuba.toml");
        fs::write(&real, "# mío\n[look]\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink("../dotfiles/tsuba.toml", &path).unwrap();
        guardar(&path, aztlan()).unwrap();
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
        let con_tema = "# mío\n[look]\ntheme = \"aztlan\"\n";
        assert_eq!(fs::read_to_string(&real).unwrap(), con_tema);
        let modo = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(modo & 0o777, 0o600, "conserva sus permisos");

        // Uno cuyo archivo todavía no existe: se crea allá.
        fs::remove_file(&real).unwrap();
        guardar(&path, aztlan()).unwrap();
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
        assert!(fs::read_to_string(&real).unwrap().contains("aztlan"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_writer_keeps_the_order() {
        let dir = scratch("escritor");
        let path = dir.join("tsuba.toml");
        let escritor = Escritor::nuevo(path.clone());
        for opacidad in [0.6, 0.7, 0.8] {
            drop(escritor.guardar(Cambio::Opacidad(opacidad)));
        }
        // Al soltarlo termina lo que le falta, y avisa.
        let hecho = escritor.terminar();
        assert_eq!(
            hecho.recv_timeout(std::time::Duration::from_secs(20)),
            Ok(())
        );
        assert_eq!(load(&path).unwrap().0.look.opacity, 0.8);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saved_numbers_are_round() {
        for (opacity, escrito) in [
            (0.86, "0.86"),
            (0.8612, "0.86"),
            (0.55, "0.55"),
            (1.0, "1.0"),
        ] {
            assert_eq!(
                tras("opacidad", "", Cambio::Opacidad(opacity)).unwrap(),
                format!("[look]\nopacity = {escrito}\n")
            );
        }
        assert_eq!(
            tras("tamano", "", fuente()).unwrap(),
            "[font]\nfamily = \"Iosevka\"\nsize = 14.1\n"
        );
    }

    #[test]
    fn saving_edits_an_inline_table() {
        for antes in [
            "look = { opacity = 0.9 } # mío\n",
            "look = { theme = \"placa\", opacity = 0.9 }\n",
            "look = {}\n",
            "look.opacity = 0.9\n",
            "look = { theme = 5 }\nfont = { size = 15 }\n",
        ] {
            let texto = tras("en-linea", antes, aztlan()).unwrap();
            let config = parse(&texto).unwrap_or_else(|err| panic!("{texto}: {err}"));
            assert_eq!(config.look.theme.as_deref(), Some("aztlan"), "{texto}");
            assert_eq!(config.look.opacity, parse(antes).unwrap().look.opacity);
            assert_eq!(texto.contains("# mío"), antes.contains("# mío"));
            assert!(!texto.contains("[look]"), "{texto}");
        }
        let texto = tras("fuente-en-linea", "font = { size = 15 }\n", fuente()).unwrap();
        let font = parse(&texto).unwrap().font;
        assert_eq!((font.family.as_deref(), font.size), (Some("Iosevka"), 14.1));
    }

    #[test]
    fn the_config_reads_avisos() {
        assert_eq!(
            parse("[avisos]\nsonido = false").unwrap().avisos,
            AvisosConfig {
                mostrar: true,
                sonido: false,
                esperar: 60.0,
                escritorio: false,
            }
        );
        assert_eq!(
            parse("[font]\nsize = 15").unwrap().avisos,
            AvisosConfig {
                mostrar: true,
                sonido: true,
                esperar: 60.0,
                escritorio: false,
            }
        );
        assert!(
            parse("[avisos]\nescritorio = true")
                .unwrap()
                .avisos
                .escritorio
        );
        assert!(parse("[avisos]\nsonidos = false").is_err());
    }

    #[test]
    fn esperar_reads_and_falls_back() {
        let (config, aviso) = load_text("[avisos]\nesperar = 90").unwrap();
        assert_eq!((config.avisos.esperar, aviso), (90.0, None));
        assert_eq!(config.avisos.espera(), std::time::Duration::from_secs(90));
        // Sin él, 60 s.
        let (config, aviso) = load_text("[avisos]\nsonido = false").unwrap();
        assert_eq!((config.avisos.esperar, aviso), (60.0, None));
        assert_eq!(
            AvisosConfig::default().espera(),
            std::time::Duration::from_secs(60)
        );
        // Fuera de 10 a 300, o lo que no es un número: los de fábrica, y se dice.
        for esperar in ["5", "301", "\"mucho\""] {
            let (config, aviso) =
                load_text(&format!("[avisos]\nsonido = false\nesperar = {esperar}")).unwrap();
            assert_eq!(
                (config.avisos.esperar, config.avisos.sonido),
                (60.0, false),
                "{esperar}"
            );
            assert!(aviso.unwrap().contains("avisos.esperar"), "{esperar}");
        }
    }

    #[test]
    fn config_rejects_unknown_keys() {
        assert!(parse("[fnt]\nsize = 15").is_err());
        assert!(parse("[font]\nsise = 15").is_err());
    }

    #[test]
    fn config_reads_plugins() {
        let config = parse(
            "[plugins]\nlist = [{ name = \"eco\", command = \"/x/eco\", args = [\"-v\"] }, { name = \"b\", command = \"b\" }]",
        )
        .unwrap();
        let list = config.plugins.to_start();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "eco");
        assert_eq!(list[0].command, PathBuf::from("/x/eco"));
        assert_eq!(list[0].args, ["-v"]);
        // Los de la configuración se pidieron: si no están, se avisa.
        assert!(!list[0].optional && !list[1].optional);
        assert!(list[1].args.is_empty());
        // Sin `[plugins]`, los de fábrica; con una lista vacía, ninguno.
        assert_eq!(Config::default().plugins.to_start(), default_plugins());
        assert!(
            parse("[plugins]\nlist = []")
                .unwrap()
                .plugins
                .to_start()
                .is_empty()
        );
        // Un nombre que no sirve para la ruta de su registro, o un campo que no existe.
        assert!(parse("[plugins]\nlist = [{ name = \"../x\", command = \"x\" }]").is_err());
        assert!(parse("[plugins]\nlist = [{ name = \"\", command = \"x\" }]").is_err());
        assert!(
            parse("[plugins]\nlist = [{ name = \"x\", command = \"x\", optional = true }]")
                .is_err()
        );
    }

    #[test]
    fn debug_builds_use_their_own_dir() {
        // Las de desarrollo no usan la carpeta de la Tsuba de diario; con `--release`, las pruebas son de esa build.
        let dir = state_dir();
        let want = if cfg!(debug_assertions) {
            "tsuba-dev"
        } else {
            "tsuba"
        };
        assert!(dir.ends_with(want), "{}", dir.display());
    }

    #[test]
    fn config_path_follows_xdg() {
        let path = config_path();
        assert!(path.ends_with("tsuba/tsuba.toml"), "{}", path.display());
    }
}
