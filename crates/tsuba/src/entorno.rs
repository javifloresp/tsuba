//! Lo que cada panel sabe de Tsuba: dónde está `tsuba-agentes`, su carpeta al frente del `PATH` y, si esta build trae
//! `paneles/`, el plugin `tsuba` de Claude Code en `CLAUDE_CODE_PLUGIN_DIRS` y, con zsh, su arranque
//! (`paneles/zsh/.zshenv`) en `ZDOTDIR`. Se calcula una vez al arrancar la app (`de_la_app`); `App::spawn` solo lo
//! copia, sin tocar el disco.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use tsuba_plugin::{AGENTES_ENV, BIN_ENV, PLUGIN_DIRS_ENV, PLUGIN_ENV, ZDOTDIR_ENV};

/// El arranque de zsh de los paneles, dentro de `paneles/`: `ZDOTDIR` apunta ahí y zsh lee su `.zshenv`.
const ZSH: &str = "zsh";

/// Las variables de Tsuba para el entorno de cada panel, local o remoto.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entorno {
    pub vars: Vec<(String, String)>,
}

impl Entorno {
    /// Puro: `agentes` es la ruta de `tsuba-agentes` (`plugins::find`), `paneles` la de `tsuba_plugin::paneles`, `env`
    /// lee el entorno de la app y `shell` es la de sus paneles (su `$SHELL`). Sin `agentes`, vacío. Sin `paneles`: solo
    /// `TSUBA_AGENTES`, `TSUBA_BIN` y `PATH`. Con `paneles` y una shell que se llama `zsh`, además `ZDOTDIR` y, si la
    /// app traía uno, `TSUBA_ZDOTDIR` (`zsh`).
    ///
    /// Una app abierta desde un panel de otra Tsuba (una build de desarrollo desde la instalada) trae lo de aquella:
    /// su `TSUBA_BIN` sale del `PATH` y su `TSUBA_PLUGIN` de `CLAUDE_CODE_PLUGIN_DIRS`. Si no, Claude Code cargaría dos
    /// plugins `tsuba`: los skills dos veces y, si sus hooks difieren, dos `pide` por permiso.
    pub(crate) fn de(
        agentes: Option<&Path>,
        paneles: Option<&Path>,
        env: &dyn Fn(&str) -> Option<OsString>,
        shell: Option<&str>,
    ) -> Entorno {
        let Some(agentes) = agentes else {
            return Entorno::default();
        };
        let bin = agentes.parent().unwrap_or(Path::new("")).to_path_buf();
        let texto = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
        let mut vars = vec![
            (AGENTES_ENV.to_owned(), texto(agentes.as_os_str())),
            (BIN_ENV.to_owned(), texto(bin.as_os_str())),
        ];
        // La nuestra al frente y, detrás, el `PATH` de la app sin ella ni la de otra Tsuba. Si no se puede escribir así
        // (la carpeta lleva «:») o no es UTF-8, el `PATH` no se toca: el panel hereda el de la app.
        let otra_bin = env(BIN_ENV).map(PathBuf::from);
        let de_la_app = env("PATH");
        let path = std::iter::once(bin.clone()).chain(
            de_la_app
                .iter()
                .flat_map(std::env::split_paths)
                .filter(|d| *d != bin && Some(d) != otra_bin.as_ref()),
        );
        if let Some(path) = std::env::join_paths(path)
            .ok()
            .and_then(|p| p.into_string().ok())
        {
            vars.push(("PATH".to_owned(), path));
        }
        if let Some(paneles) = paneles {
            let plugin = paneles.join("tsuba");
            vars.push((PLUGIN_ENV.to_owned(), texto(plugin.as_os_str())));
            // Igual que el `PATH`: lo que no se puede escribir no se toca.
            let antes = env(PLUGIN_DIRS_ENV).map(|d| sin(&d, env(PLUGIN_ENV).as_deref()));
            if let Some(dirs) = tsuba_plugin::plugin_dirs(&plugin, antes.as_deref())
                .and_then(|d| d.into_string().ok())
            {
                vars.push((PLUGIN_DIRS_ENV.to_owned(), dirs));
            }
            vars.extend(zsh(paneles, shell, env));
        }
        Entorno { vars }
    }

    /// Lo calcula al arrancar la app (lee el disco una vez). La shell de los paneles es la del `$SHELL` de la app, la
    /// misma que les da `portable-pty`.
    pub(crate) fn de_la_app() -> Entorno {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .map(|bin| Entorno::junto_a(&bin, &|k| std::env::var_os(k)))
            .unwrap_or_default()
    }

    /// El de una app cuyo binario está en `bin`: solo cuenta el `tsuba-agentes` de al lado, nunca uno del `PATH` (una
    /// copia vieja en `~/.local/bin` pondría esa carpeta, y su `claude`, al frente). Con zsh, solo si `paneles/` trae
    /// su `.zshenv`: un `ZDOTDIR` que no lleva a nada dejaría a la persona sin sus archivos. Lee el disco.
    fn junto_a(bin: &Path, env: &dyn Fn(&str) -> Option<OsString>) -> Entorno {
        let agentes = Some(bin.join("tsuba-agentes")).filter(|p| crate::plugins::runnable(p));
        let paneles = tsuba_plugin::paneles(bin);
        let con_zsh = paneles
            .as_deref()
            .is_some_and(|p| p.join(ZSH).join(".zshenv").is_file());
        let shell = env("SHELL").and_then(|s| s.into_string().ok());
        Entorno::de(
            agentes.as_deref(),
            paneles.as_deref(),
            env,
            shell.as_deref().filter(|_| con_zsh),
        )
    }
}

/// `dirs` (separadas como el `PATH`) sin `quitar`. Si quedan sin poder escribirse así, como estaban.
fn sin(dirs: &OsStr, quitar: Option<&OsStr>) -> OsString {
    let Some(quitar) = quitar.filter(|q| !q.is_empty()).map(Path::new) else {
        return dirs.to_owned();
    };
    let quedan = std::env::split_paths(dirs).filter(|d| d != quitar);
    std::env::join_paths(quedan).unwrap_or_else(|_| dirs.to_owned())
}

/// Con zsh, sus paneles arrancan con el `.zshenv` de Tsuba (`<paneles>/zsh`, como Ghostty): devuelve `ZDOTDIR` a como
/// lo traía la app (`TSUBA_ZDOTDIR`) o lo quita, carga lo de la persona tal cual y, antes de cada prompt, deja lo de
/// Tsuba al frente. Nada si la shell no es zsh, o si alguna de las dos carpetas no se puede escribir en el entorno
/// (no es UTF-8): sin poder devolver el `ZDOTDIR` de la persona, mejor que la shell nazca como siempre.
fn zsh(
    paneles: &Path,
    shell: Option<&str>,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<(String, String)> {
    let es_zsh = shell.is_some_and(|s| Path::new(s).file_name() == Some(OsStr::new("zsh")));
    let Some(nuestro) = paneles
        .join(ZSH)
        .to_str()
        .map(str::to_owned)
        .filter(|_| es_zsh)
    else {
        return Vec::new();
    };
    let antes = match env("ZDOTDIR") {
        // Si el que trae ya es el nuestro (la app nació en un panel de Tsuba), no hay otro que devolver; guardarlo haría
        // que el arranque se cargara a sí mismo.
        Some(d) if d == OsStr::new(&nuestro) => None,
        Some(d) => match d.into_string() {
            Ok(d) => Some(d),
            Err(_) => return Vec::new(),
        },
        None => None,
    };
    std::iter::once(("ZDOTDIR".to_owned(), nuestro))
        .chain(antes.map(|d| (ZDOTDIR_ENV.to_owned(), d)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use super::*;

    const AGENTES: &str = "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes";
    const MACOS: &str = "/Applications/Tsuba.app/Contents/MacOS";
    const PANELES: &str = "/Applications/Tsuba.app/Contents/Resources/paneles";
    const PLUGIN: &str = "/Applications/Tsuba.app/Contents/Resources/paneles/tsuba";

    fn de(
        agentes: Option<&str>,
        paneles: Option<&str>,
        vars: &[(&str, &str)],
    ) -> Vec<(String, String)> {
        de_con(agentes, paneles, None, vars)
    }

    /// Como `de`, con la shell de la app.
    fn de_con(
        agentes: Option<&str>,
        paneles: Option<&str>,
        shell: Option<&str>,
        vars: &[(&str, &str)],
    ) -> Vec<(String, String)> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = move |k: &str| {
            vars.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| OsString::from(v))
        };
        Entorno::de(agentes.map(Path::new), paneles.map(Path::new), &env, shell).vars
    }

    fn par(k: &str, v: &str) -> (String, String) {
        (k.to_owned(), v.to_owned())
    }

    #[test]
    fn only_the_tsuba_agentes_beside_the_app_counts() {
        // Una build con `paneles/` y, en el PATH de la app, un `tsuba-agentes` viejo (como el de `~/.local/bin`).
        let t = std::env::temp_dir().join(format!("tsuba-entorno-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let release = t.join("repo").join("target").join("release");
        let plugin = t
            .join("repo")
            .join("paneles")
            .join("tsuba")
            .join(".claude-plugin");
        let viejo = t.join("home").join(".local").join("bin");
        for dir in [&release, &plugin, &viejo] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(plugin.join("plugin.json"), r#"{"name":"tsuba"}"#).unwrap();
        let ejecutable = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        ejecutable(&viejo.join("tsuba-agentes"));
        let path = std::env::join_paths([&viejo, Path::new("/usr/bin")]).unwrap();
        let env = move |k: &str| (k == "PATH").then(|| path.clone());

        // Sin el de al lado: nada, ni PATH ni plugin, aunque el PATH tenga otro.
        assert_eq!(Entorno::junto_a(&release, &env), Entorno::default());

        // Con el de al lado: ese.
        let agentes = release.join("tsuba-agentes");
        ejecutable(&agentes);
        let vars = Entorno::junto_a(&release, &env).vars;
        assert_eq!(
            vars[0],
            par("TSUBA_AGENTES", &agentes.display().to_string())
        );
        assert_eq!(vars[1], par("TSUBA_BIN", &release.display().to_string()));
        assert_eq!(vars.len(), 5);

        // Con zsh, el arranque de zsh solo si está en `paneles/`: sin él, un `ZDOTDIR` que no lleva a nada dejaría a la
        // persona sin sus archivos.
        let path = env("PATH");
        let con_zsh = move |k: &str| match k {
            "SHELL" => Some(OsString::from("/bin/zsh")),
            "PATH" => path.clone(),
            _ => None,
        };
        let zdotdir = |vars: &[(String, String)]| {
            vars.iter()
                .find(|(k, _)| k == "ZDOTDIR")
                .map(|(_, v)| v.clone())
        };
        assert_eq!(zdotdir(&Entorno::junto_a(&release, &con_zsh).vars), None);
        let zsh = t.join("repo").join("paneles").join("zsh");
        std::fs::create_dir_all(&zsh).unwrap();
        std::fs::write(zsh.join(".zshenv"), "").unwrap();
        assert_eq!(
            zdotdir(&Entorno::junto_a(&release, &con_zsh).vars),
            Some(zsh.display().to_string())
        );
        // Con otra shell, nada de zsh.
        let con_bash = |k: &str| (k == "SHELL").then(|| OsString::from("/bin/bash"));
        assert_eq!(zdotdir(&Entorno::junto_a(&release, &con_bash).vars), None);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_pane_gets_tsuba_in_front() {
        assert_eq!(
            de(Some(AGENTES), Some(PANELES), &[("PATH", "/usr/bin:/bin")]),
            vec![
                par("TSUBA_AGENTES", AGENTES),
                par("TSUBA_BIN", MACOS),
                par("PATH", &format!("{MACOS}:/usr/bin:/bin")),
                par("TSUBA_PLUGIN", PLUGIN),
                par("CLAUDE_CODE_PLUGIN_DIRS", PLUGIN),
            ]
        );
        // Sin paneles: sin el plugin.
        assert_eq!(
            de(Some(AGENTES), None, &[("PATH", "/usr/bin:/bin")]),
            vec![
                par("TSUBA_AGENTES", AGENTES),
                par("TSUBA_BIN", MACOS),
                par("PATH", &format!("{MACOS}:/usr/bin:/bin")),
            ]
        );
        // Sin agentes: nada.
        assert_eq!(
            de(None, Some(PANELES), &[("PATH", "/usr/bin:/bin")]),
            vec![]
        );
        // Un PATH que ya la trae no la repite; las carpetas de plugins de la persona se quedan detrás de la nuestra.
        let con = de(
            Some(AGENTES),
            Some(PANELES),
            &[
                ("PATH", &format!("/usr/bin:{MACOS}:/bin")),
                ("CLAUDE_CODE_PLUGIN_DIRS", "/Users/ana/mis-plugins"),
            ],
        );
        assert_eq!(con[2], par("PATH", &format!("{MACOS}:/usr/bin:/bin")));
        assert_eq!(
            con[4],
            par(
                "CLAUDE_CODE_PLUGIN_DIRS",
                &format!("{PLUGIN}:/Users/ana/mis-plugins")
            )
        );
        // Sin PATH en la app: solo la nuestra.
        assert_eq!(de(Some(AGENTES), None, &[])[2], par("PATH", MACOS));
        // Una carpeta de la app con «:» no se puede poner al frente del PATH ni en las de plugins: no se tocan (el panel
        // hereda los de la app), y lo demás se queda.
        assert_eq!(
            de(
                Some("/Users/ana/a:b/Tsuba.app/Contents/MacOS/tsuba-agentes"),
                Some("/Users/ana/a:b/Tsuba.app/Contents/Resources/paneles"),
                &[("PATH", "/usr/bin:/bin")],
            ),
            vec![
                par(
                    "TSUBA_AGENTES",
                    "/Users/ana/a:b/Tsuba.app/Contents/MacOS/tsuba-agentes"
                ),
                par("TSUBA_BIN", "/Users/ana/a:b/Tsuba.app/Contents/MacOS"),
                par(
                    "TSUBA_PLUGIN",
                    "/Users/ana/a:b/Tsuba.app/Contents/Resources/paneles/tsuba"
                ),
            ]
        );
        // Un PATH o unas carpetas de plugins de la app que no son UTF-8 no se tocan en vez de estropearlos.
        let raro = || OsString::from_vec(b"/usr/bin:/opt/\xff/bin".to_vec());
        let env = |k: &str| (k == "PATH" || k == PLUGIN_DIRS_ENV).then(raro);
        let vars = Entorno::de(
            Some(Path::new(AGENTES)),
            Some(Path::new(PANELES)),
            &env,
            None,
        )
        .vars;
        assert_eq!(
            vars,
            vec![
                par("TSUBA_AGENTES", AGENTES),
                par("TSUBA_BIN", MACOS),
                par("TSUBA_PLUGIN", PLUGIN),
            ]
        );
    }

    #[test]
    fn another_tsuba_is_left_behind() {
        // Una build de desarrollo abierta desde un panel de la instalada: trae su carpeta en el `PATH` y su plugin en
        // las carpetas de plugins. Se van; lo de la persona se queda.
        const DEV: &str = "/Users/ana/Sites/tsuba/target/release";
        let dev_agentes = format!("{DEV}/tsuba-agentes");
        let dev_plugin = "/Users/ana/Sites/tsuba/paneles/tsuba";
        let de_la_instalada = |dirs: &str| {
            de(
                Some(&dev_agentes),
                Some("/Users/ana/Sites/tsuba/paneles"),
                &[
                    ("PATH", &format!("{MACOS}:/usr/bin:/bin")),
                    ("TSUBA_BIN", MACOS),
                    ("TSUBA_PLUGIN", PLUGIN),
                    ("CLAUDE_CODE_PLUGIN_DIRS", dirs),
                ],
            )
        };
        let vars = de_la_instalada(&format!("{PLUGIN}:/Users/ana/mis-plugins"));
        assert_eq!(vars[2], par("PATH", &format!("{DEV}:/usr/bin:/bin")));
        assert_eq!(vars[3], par("TSUBA_PLUGIN", dev_plugin));
        assert_eq!(
            vars[4],
            par(
                "CLAUDE_CODE_PLUGIN_DIRS",
                &format!("{dev_plugin}:/Users/ana/mis-plugins")
            )
        );
        // Con «/» al final también es la misma; si era la única, queda solo la nuestra.
        let vars = de_la_instalada(&format!("{PLUGIN}/"));
        assert_eq!(vars[4], par("CLAUDE_CODE_PLUGIN_DIRS", dev_plugin));
        // La misma app abierta desde su propio panel: nada que quitar, nada repetido.
        let vars = de(
            Some(AGENTES),
            Some(PANELES),
            &[
                ("PATH", &format!("{MACOS}:/usr/bin")),
                ("TSUBA_BIN", MACOS),
                ("TSUBA_PLUGIN", PLUGIN),
                ("CLAUDE_CODE_PLUGIN_DIRS", PLUGIN),
            ],
        );
        assert_eq!(vars[2], par("PATH", &format!("{MACOS}:/usr/bin")));
        assert_eq!(vars[4], par("CLAUDE_CODE_PLUGIN_DIRS", PLUGIN));
    }

    #[test]
    fn zsh_gets_zdotdir_only_with_paneles() {
        let zsh = format!("{PANELES}/zsh");
        let zdotdir = |vars: &[(String, String)]| {
            vars.iter()
                .filter(|(k, _)| k == "ZDOTDIR" || k == "TSUBA_ZDOTDIR")
                .cloned()
                .collect::<Vec<_>>()
        };
        let path = ("PATH", "/usr/bin:/bin");
        // zsh y paneles: `ZDOTDIR` al nuestro, después de lo demás.
        let vars = de_con(Some(AGENTES), Some(PANELES), Some("/bin/zsh"), &[path]);
        assert_eq!(vars.last(), Some(&par("ZDOTDIR", &zsh)));
        assert_eq!(vars.len(), 6);
        // Otro zsh (el de Homebrew) también.
        let vars = de_con(
            Some(AGENTES),
            Some(PANELES),
            Some("/opt/homebrew/bin/zsh"),
            &[path],
        );
        assert_eq!(zdotdir(&vars), vec![par("ZDOTDIR", &zsh)]);
        // La app trae `ZDOTDIR`: se guarda en `TSUBA_ZDOTDIR` para devolverlo.
        let vars = de_con(
            Some(AGENTES),
            Some(PANELES),
            Some("/bin/zsh"),
            &[path, ("ZDOTDIR", "/Users/ana/.config/zsh")],
        );
        assert_eq!(
            zdotdir(&vars),
            vec![
                par("ZDOTDIR", &zsh),
                par("TSUBA_ZDOTDIR", "/Users/ana/.config/zsh")
            ]
        );
        // Uno vacío también es uno que traía.
        let vars = de_con(
            Some(AGENTES),
            Some(PANELES),
            Some("/bin/zsh"),
            &[path, ("ZDOTDIR", "")],
        );
        assert_eq!(
            zdotdir(&vars),
            vec![par("ZDOTDIR", &zsh), par("TSUBA_ZDOTDIR", "")]
        );
        // Si el que trae ya es el nuestro (la app nació en un panel de Tsuba), no hay otro que devolver: guardarlo haría
        // que el arranque se cargara a sí mismo.
        let vars = de_con(
            Some(AGENTES),
            Some(PANELES),
            Some("/bin/zsh"),
            &[path, ("ZDOTDIR", &zsh)],
        );
        assert_eq!(zdotdir(&vars), vec![par("ZDOTDIR", &zsh)]);
        // Uno que no es UTF-8 no se puede devolver: entonces nada de zsh, y la shell nace como siempre.
        let raro = |k: &str| (k == "ZDOTDIR").then(|| OsString::from_vec(b"/opt/\xff".to_vec()));
        let vars = Entorno::de(
            Some(Path::new(AGENTES)),
            Some(Path::new(PANELES)),
            &raro,
            Some("/bin/zsh"),
        )
        .vars;
        assert_eq!(zdotdir(&vars), vec![]);
        // Sin paneles, con otra shell o sin shell: nada de zsh.
        for (paneles, shell) in [
            (None, Some("/bin/zsh")),
            (Some(PANELES), Some("/bin/bash")),
            (Some(PANELES), Some("/usr/local/bin/fish")),
            (Some(PANELES), Some("/bin/zsh-viejo")),
            (Some(PANELES), None),
        ] {
            let vars = de_con(Some(AGENTES), paneles, shell, &[path]);
            assert_eq!(zdotdir(&vars), vec![], "{paneles:?} {shell:?}");
        }
        // Sin agentes, nada de nada.
        assert_eq!(
            de_con(None, Some(PANELES), Some("/bin/zsh"), &[path]),
            vec![]
        );
    }

    // --- zsh de verdad ---
    //
    // Cada prueba arma una casa falsa en una carpeta temporal, con archivos de una persona inventada, y una Tsuba falsa
    // con el `.zshenv` del repo. Nunca se leen los archivos de quien corre las pruebas: el entorno empieza vacío.

    /// Una carpeta temporal propia, que se borra al terminar.
    struct Temporal(PathBuf);

    impl Temporal {
        fn new(nombre: &str) -> Temporal {
            let dir = std::env::temp_dir()
                .join(format!("tsuba-entorno-zsh-{}-{nombre}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temporal(dir)
        }
    }

    impl Drop for Temporal {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Un ejecutable que no hace nada, con sus carpetas.
    fn ejecutable(p: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Un archivo de texto, con sus carpetas.
    fn archivo(p: &Path, texto: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, texto).unwrap();
    }

    /// Una Tsuba falsa en `raiz`: `Contents/MacOS/{tsuba-agentes, claude}` y `Contents/Resources/paneles` con el plugin
    /// y el `.zshenv` del repo. Devuelve las rutas de `tsuba-agentes` y de `paneles`.
    fn tsuba_falsa(raiz: &Path) -> (PathBuf, PathBuf) {
        let contents = raiz.join("Contents");
        let agentes = contents.join("MacOS").join("tsuba-agentes");
        ejecutable(&agentes);
        ejecutable(&contents.join("MacOS").join("claude"));
        let paneles = contents.join("Resources").join("paneles");
        archivo(
            &paneles
                .join("tsuba")
                .join(".claude-plugin")
                .join("plugin.json"),
            r#"{"name":"tsuba"}"#,
        );
        let zshenv = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../paneles/zsh/.zshenv");
        archivo(
            &paneles.join("zsh").join(".zshenv"),
            &std::fs::read_to_string(&zshenv).unwrap(),
        );
        (agentes, paneles)
    }

    /// El `PATH` de la app en las pruebas.
    const PATH_DE_LA_APP: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

    /// El entorno de un panel de la Tsuba falsa, con zsh, como lo calcula la app. `vars` es el resto del entorno de la
    /// app.
    fn del_panel(agentes: &Path, paneles: &Path, vars: &[(&str, &str)]) -> Vec<(String, String)> {
        let vars: Vec<(String, String)> = std::iter::once(("PATH", PATH_DE_LA_APP))
            .chain(vars.iter().copied())
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let env = move |k: &str| {
            vars.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| OsString::from(v))
        };
        Entorno::de(Some(agentes), Some(paneles), &env, Some("/bin/zsh")).vars
    }

    /// `/bin/zsh` con la casa `home` y, además del `PATH` de la app, solo `entorno` (nada del de quien corre las
    /// pruebas). Con `interactiva`, de login e interactiva como la de un panel, y `lineas` es lo que escribe la persona
    /// (tras cada una hay un prompt, con sus hooks); si no, `zsh -c lineas`. Su salida y lo que escribió en stderr (los
    /// prompts), o `None` si no hay zsh.
    fn zsh(
        home: &Path,
        entorno: &[(String, String)],
        interactiva: bool,
        lineas: &str,
    ) -> Option<(String, String)> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if !Path::new("/bin/zsh").is_file() {
            return None;
        }
        let mut zsh = Command::new("/bin/zsh");
        if interactiva {
            zsh.args(["-l", "-i"]).stdin(Stdio::piped());
        } else {
            zsh.args(["-c", lineas]).stdin(Stdio::null());
        }
        let mut hijo = zsh
            .env_clear()
            .env("HOME", home)
            .env("TERM", "dumb")
            .env("PATH", PATH_DE_LA_APP)
            .envs(entorno.iter().map(|(k, v)| (k, v)))
            .current_dir(home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if interactiva {
            hijo.stdin
                .take()
                .unwrap()
                .write_all(lineas.as_bytes())
                .unwrap();
        }
        let salida = hijo.wait_with_output().unwrap();
        let texto = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        Some((texto(&salida.stdout), texto(&salida.stderr)))
    }

    /// El valor del renglón `clave=…` de la salida.
    fn valor<'a>(salida: &'a str, clave: &str) -> Option<&'a str> {
        salida
            .lines()
            .find_map(|l| l.strip_prefix(clave)?.strip_prefix('='))
    }

    /// Lo que escribe la persona para ver cómo quedó su shell.
    const MIRAR: &str = r#"print -r -- "claude=$(command -v claude)"
print -r -- "A=$A"
print -r -- "dirs=$CLAUDE_CODE_PLUGIN_DIRS"
print -r -- "zdotdir=${ZDOTDIR-sin}"
print -r -- "tsuba_zdotdir=${TSUBA_ZDOTDIR-sin}"
print -r -- "histfile=$HISTFILE"
print -r -- "tipo=${(t)path}"
print -r -- "path=$PATH"
"#;

    #[test]
    fn zsh_drops_another_tsuba_plugin() {
        // Una shell que trae el plugin de otra Tsuba en sus carpetas de plugins (de antes, o de su `.zshrc`): antes de
        // cada comando queda el de esta, con las de la persona, sin el otro.
        let t = Temporal::new("otro-plugin");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("Tsuba.app"));
        let home = t.0.join("casa");
        std::fs::create_dir_all(&home).unwrap();
        let mut entorno = del_panel(&agentes, &paneles, &[]);
        let otra = "/Applications/Otra/Tsuba.app/Contents/Resources/paneles/tsuba";
        let dirs = format!("{otra}:/Users/ana/mis-plugins:/Users/ana/Sites/tsuba/paneles/tsuba/");
        for (k, v) in &mut entorno {
            if k == "CLAUDE_CODE_PLUGIN_DIRS" {
                v.clone_from(&dirs);
            }
        }
        let Some((salida, _)) = zsh(&home, &entorno, true, MIRAR) else {
            return;
        };
        let plugin = paneles.join("tsuba").display().to_string();
        assert_eq!(
            valor(&salida, "dirs"),
            Some(format!("{plugin}:/Users/ana/mis-plugins").as_str()),
            "{salida}"
        );
    }

    #[test]
    fn the_person_files_run_and_tsuba_still_wins() {
        let t = Temporal::new("gana");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("Tsuba [prueba].app"));
        let home = t.0.join("casa de ana");
        // Una persona como tantas: su `.zprofile` y su `.zshrc` ponen sus carpetas (con un `claude` cada una) al
        // frente, sin repetir (`typeset -U path`); tiene compinit, su historial, sus plugins de Claude y un hook que
        // vuelve a poner una carpeta suya delante antes de cada prompt (como mise o direnv). Su prompt enseña la
        // primera carpeta del `path`.
        archivo(&home.join(".zshenv"), "export A=1\n");
        archivo(&home.join(".zprofile"), "path=(~/fake/bin $path)\n");
        archivo(
            &home.join(".zshrc"),
            "typeset -U path\n\
             path=(~/.local/bin ~/fake/bin $path)\n\
             HISTFILE=${ZDOTDIR:-$HOME}/.zsh_history\n\
             SAVEHIST=1000 HISTSIZE=1000\n\
             export CLAUDE_CODE_PLUGIN_DIRS=$HOME/mis-plugins\n\
             autoload -Uz add-zsh-hook compinit && compinit -i\n\
             _como_mise() { path=(~/fake/bin $path) }\n\
             add-zsh-hook precmd _como_mise\n\
             setopt prompt_subst\n\
             PS1='prompt=${path[1]}'$'\\n'\n",
        );
        ejecutable(&home.join(".local/bin/claude"));
        ejecutable(&home.join("fake/bin/claude"));
        let entorno = del_panel(&agentes, &paneles, &[]);
        let tsuba_bin = agentes.parent().unwrap().display().to_string();
        let plugin = paneles.join("tsuba").display().to_string();
        let casa = home.display().to_string();

        // Lo que escribe la persona, y luego otra vez tras poner una carpeta suya delante a mano.
        let lineas = format!(
            "{MIRAR}path=(~/.local/bin $path)\nprint -r -- \"otra_vez=$(command -v claude)\"\n"
        );
        let Some((salida, prompts)) = zsh(&home, &entorno, true, &lineas) else {
            return;
        };
        let ver = |clave| valor(&salida, clave).unwrap_or_else(|| panic!("{clave}: {salida}"));
        assert_eq!(ver("A"), "1", "su .zshenv");
        // El primer comando ya la ve, aunque en el primer prompt su hook corrió después del de Tsuba.
        assert_eq!(ver("claude"), format!("{tsuba_bin}/claude"));
        assert_eq!(
            ver("otra_vez"),
            format!("{tsuba_bin}/claude"),
            "antes de cada comando"
        );
        // Desde el segundo prompt, el de Tsuba es el último hook: el prompt ya la ve delante, también tras el
        // `path=(…)` a mano.
        let prompts: Vec<&str> = prompts
            .split("prompt=")
            .skip(1)
            .filter_map(|p| p.lines().next())
            .collect();
        assert!(prompts.len() > 3, "{prompts:?}");
        assert!(
            prompts[1..].iter().all(|p| *p == tsuba_bin),
            "antes de cada prompt: {prompts:?}"
        );
        assert_eq!(ver("dirs"), format!("{plugin}:{casa}/mis-plugins"));
        // Lo de la persona, como siempre: sin `ZDOTDIR` (no lo tenía), su historial y su compinit en su casa, su
        // `path` sin repetir y con sus carpetas detrás de la de Tsuba, una sola vez.
        assert_eq!(ver("zdotdir"), "sin");
        assert_eq!(ver("tsuba_zdotdir"), "sin");
        assert_eq!(ver("histfile"), format!("{casa}/.zsh_history"));
        assert!(ver("tipo").contains("unique"), "{}", ver("tipo"));
        let path: Vec<&str> = ver("path").split(':').collect();
        assert_eq!(path[0], tsuba_bin);
        assert_eq!(path.iter().filter(|d| **d == tsuba_bin).count(), 1);
        assert!(path.contains(&format!("{casa}/.local/bin").as_str()));
        assert!(home.join(".zcompdump").is_file(), "compinit en su casa");
        assert!(home.join(".zsh_history").is_file(), "su historial");
        // En la carpeta de Tsuba no se escribe nada.
        let nuestros: Vec<_> = std::fs::read_dir(paneles.join("zsh"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(nuestros, vec![OsString::from(".zshenv")]);

        // Una shell no interactiva (la de un `zsh -c` de un programa) lee el `.zshenv` de la persona, sin `ZDOTDIR`
        // de Tsuba y sin nada más de Tsuba.
        let salida = zsh(
            &home,
            &entorno,
            false,
            r#"print -r -- "A=$A zdotdir=${ZDOTDIR-sin} hook=${+functions[_tsuba_al_frente]}""#,
        )
        .unwrap()
        .0;
        assert_eq!(salida.trim(), "A=1 zdotdir=sin hook=0");
    }

    #[test]
    fn the_person_zdotdir_is_respected() {
        let t = Temporal::new("zdotdir");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("Tsuba.app"));
        let tsuba_bin = agentes.parent().unwrap().display().to_string();
        let rc = "HISTFILE=${ZDOTDIR:-$HOME}/.zsh_history\nprint -r -- rc=";

        // La app trae `ZDOTDIR` (otra): se leen los de esa carpeta, no los de la casa, y queda como venía.
        let home = t.0.join("casa");
        let otra = t.0.join("otra");
        archivo(&home.join(".zshenv"), "export A=casa\n");
        archivo(&home.join(".zshrc"), &format!("{rc}casa\n"));
        archivo(&otra.join(".zshenv"), "export A=otra\n");
        archivo(&otra.join(".zshrc"), &format!("{rc}otra\n"));
        let entorno = del_panel(
            &agentes,
            &paneles,
            &[("ZDOTDIR", &otra.display().to_string())],
        );
        let Some((salida, _)) = zsh(&home, &entorno, true, MIRAR) else {
            return;
        };
        let ver = |clave| valor(&salida, clave).unwrap_or_else(|| panic!("{clave}: {salida}"));
        assert_eq!(ver("rc"), "otra");
        assert_eq!(ver("A"), "otra");
        assert_eq!(ver("zdotdir"), otra.display().to_string());
        assert_eq!(ver("tsuba_zdotdir"), "sin");
        assert_eq!(ver("histfile"), format!("{}/.zsh_history", otra.display()));
        assert_eq!(ver("claude"), format!("{tsuba_bin}/claude"));

        // Sin `ZDOTDIR` en la app, pero el `.zshenv` de la persona pone el suyo: zsh lee de ahí lo demás.
        let home = t.0.join("casa-config");
        let config = home.join(".config").join("zsh");
        archivo(
            &home.join(".zshenv"),
            "export ZDOTDIR=$HOME/.config/zsh\nexport A=1\n",
        );
        archivo(&home.join(".zshrc"), &format!("{rc}casa\n"));
        archivo(&config.join(".zshrc"), &format!("{rc}config\n"));
        let entorno = del_panel(&agentes, &paneles, &[]);
        let salida = zsh(&home, &entorno, true, MIRAR).unwrap().0;
        let ver = |clave| valor(&salida, clave).unwrap_or_else(|| panic!("{clave}: {salida}"));
        assert_eq!(ver("rc"), "config");
        assert_eq!(ver("zdotdir"), config.display().to_string());
        assert_eq!(
            ver("histfile"),
            format!("{}/.zsh_history", config.display())
        );
        assert_eq!(ver("claude"), format!("{tsuba_bin}/claude"));
    }

    #[test]
    fn a_colon_keeps_tsuba_out_of_path_and_plugins() {
        // Como la app (tarea 3): una carpeta con «:» no se puede poner en el `PATH` ni en las de plugins, así que la
        // shell tampoco la pone; lo de la persona queda como ella lo dejó.
        let t = Temporal::new("dos-puntos");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("a:b").join("Tsuba.app"));
        let home = t.0.join("casa");
        archivo(
            &home.join(".zshrc"),
            "typeset -U path\npath=(~/.local/bin $path)\nexport CLAUDE_CODE_PLUGIN_DIRS=$HOME/mis-plugins\n",
        );
        ejecutable(&home.join(".local/bin/claude"));
        let entorno = del_panel(&agentes, &paneles, &[]);
        assert!(entorno.iter().any(|(k, _)| k == "ZDOTDIR"));
        assert!(
            !entorno
                .iter()
                .any(|(k, _)| k == "PATH" || k == PLUGIN_DIRS_ENV)
        );
        let Some((salida, _)) = zsh(&home, &entorno, true, MIRAR) else {
            return;
        };
        let ver = |clave| valor(&salida, clave).unwrap_or_else(|| panic!("{clave}: {salida}"));
        assert_eq!(
            ver("claude"),
            format!("{}/.local/bin/claude", home.display())
        );
        assert_eq!(ver("dirs"), format!("{}/mis-plugins", home.display()));
        assert!(!ver("path").contains("a:b"), "{}", ver("path"));
        assert!(!ver("path").contains("Tsuba.app"), "{}", ver("path"));
    }

    #[test]
    fn what_the_person_zshenv_loads_sees_its_own_folder() {
        // Un plugin que su `.zshenv` carga se busca a sí mismo con `${0:A:h}`, y sus funciones ven su nombre en `$0`:
        // igual que fuera de Tsuba.
        let t = Temporal::new("cero");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("Tsuba.app"));
        let home = t.0.join("casa");
        archivo(
            &home.join(".zshenv"),
            "source ~/.zsh/mi-plugin/mi-plugin.zsh\nf() { export F0=$0 }\nf\n",
        );
        archivo(
            &home.join(".zsh/mi-plugin/mi-plugin.zsh"),
            "export MI_PLUGIN=${0:A:h}\n",
        );
        let entorno = del_panel(&agentes, &paneles, &[]);
        let lineas = "print -r -- \"plugin=$MI_PLUGIN\"\nprint -r -- \"f0=$F0\"\n";
        let Some((salida, _)) = zsh(&home, &entorno, true, lineas) else {
            return;
        };
        let suya = home.join(".zsh/mi-plugin").canonicalize().unwrap();
        assert_eq!(
            valor(&salida, "plugin"),
            Some(suya.to_str().unwrap()),
            "{salida}"
        );
        assert_eq!(valor(&salida, "f0"), Some("f"), "{salida}");
    }

    #[test]
    fn a_fatal_error_in_the_person_zshenv_keeps_tsuba_s_hook() {
        // Un `${X?…}` en su `.zshenv` corta el arranque, como fuera de Tsuba: ni el resto de ese archivo, ni su
        // `.zprofile`, ni su `.zshrc`. Pero el hook de Tsuba ya quedó puesto y no queda nada de Tsuba suelto.
        let t = Temporal::new("fatal");
        let (agentes, paneles) = tsuba_falsa(&t.0.join("Tsuba.app"));
        let home = t.0.join("casa");
        archivo(
            &home.join(".zshenv"),
            "export A=1\n: ${NADA?falta}\nexport B=1\n",
        );
        archivo(&home.join(".zprofile"), "export PROF=1\n");
        archivo(&home.join(".zshrc"), "export RC=1\n");
        let entorno = del_panel(&agentes, &paneles, &[]);
        let tsuba_bin = agentes.parent().unwrap().display().to_string();
        let lineas = r#"print -r -- "cargado=${A-}${B-}${PROF-}${RC-}"
print -r -- "zdotdir=${ZDOTDIR-sin}"
print -r -- "hooks=${(M)precmd_functions:#_tsuba_al_frente}/${(M)preexec_functions:#_tsuba_al_frente}"
print -r -- "claude=$(command -v claude)"
print -r -- "variables=${(k)parameters[(I)*tsuba*]}"
print -r -- "funciones=${(k)functions[(I)*tsuba*]}"
"#;
        let Some((salida, _)) = zsh(&home, &entorno, true, lineas) else {
            return;
        };
        let ver = |clave| valor(&salida, clave).unwrap_or_else(|| panic!("{clave}: {salida}"));
        assert_eq!(ver("cargado"), "1", "solo lo de antes del error");
        assert_eq!(ver("zdotdir"), "sin");
        assert_eq!(ver("hooks"), "_tsuba_al_frente/_tsuba_al_frente");
        assert_eq!(ver("claude"), format!("{tsuba_bin}/claude"));
        assert_eq!(ver("variables"), "");
        assert_eq!(ver("funciones"), "_tsuba_al_frente");
    }
}
