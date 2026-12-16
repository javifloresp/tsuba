//! Lo que cada panel sabe de Tsuba: dónde está `tsuba-agentes`, su carpeta al frente del `PATH` y, si esta build trae
//! `paneles/`, el plugin `tsuba` de Claude Code en `CLAUDE_CODE_PLUGIN_DIRS`. Se calcula una vez al arrancar la app
//! (`de_la_app`); `App::spawn` solo lo copia, sin tocar el disco.

use std::ffi::OsString;
use std::path::Path;

use tsuba_plugin::{AGENTES_ENV, BIN_ENV, PLUGIN_DIRS_ENV, PLUGIN_ENV};

/// Las variables de Tsuba para el entorno de cada panel, local o remoto.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entorno {
    pub vars: Vec<(String, String)>,
}

impl Entorno {
    /// Puro: `agentes` es la ruta de `tsuba-agentes` (`plugins::find`), `paneles` la de `tsuba_plugin::paneles`, `env`
    /// lee el entorno de la app. Sin `agentes`, vacío. Sin `paneles`: solo `TSUBA_AGENTES`, `TSUBA_BIN` y `PATH`.
    pub(crate) fn de(
        agentes: Option<&Path>,
        paneles: Option<&Path>,
        env: &dyn Fn(&str) -> Option<OsString>,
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
        // La nuestra al frente y, detrás, el `PATH` de la app sin ella. Si no se puede escribir así (la carpeta lleva
        // «:») o no es UTF-8, el `PATH` no se toca: el panel hereda el de la app.
        let de_la_app = env("PATH");
        let path = std::iter::once(bin.clone()).chain(
            de_la_app
                .iter()
                .flat_map(std::env::split_paths)
                .filter(|d| *d != bin),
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
            if let Some(dirs) = tsuba_plugin::plugin_dirs(&plugin, env(PLUGIN_DIRS_ENV).as_deref())
                .and_then(|d| d.into_string().ok())
            {
                vars.push((PLUGIN_DIRS_ENV.to_owned(), dirs));
            }
        }
        Entorno { vars }
    }

    /// Lo calcula al arrancar la app (lee el disco una vez).
    pub(crate) fn de_la_app() -> Entorno {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .map(|bin| Entorno::junto_a(&bin, &|k| std::env::var_os(k)))
            .unwrap_or_default()
    }

    /// El de una app cuyo binario está en `bin`: solo cuenta el `tsuba-agentes` de al lado, nunca uno del `PATH` (una
    /// copia vieja en `~/.local/bin` pondría esa carpeta, y su `claude`, al frente). Lee el disco.
    fn junto_a(bin: &Path, env: &dyn Fn(&str) -> Option<OsString>) -> Entorno {
        let agentes = Some(bin.join("tsuba-agentes")).filter(|p| crate::plugins::runnable(p));
        Entorno::de(
            agentes.as_deref(),
            tsuba_plugin::paneles(bin).as_deref(),
            env,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt;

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
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = move |k: &str| {
            vars.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| OsString::from(v))
        };
        Entorno::de(agentes.map(Path::new), paneles.map(Path::new), &env).vars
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
        let vars = Entorno::de(Some(Path::new(AGENTES)), Some(Path::new(PANELES)), &env).vars;
        assert_eq!(
            vars,
            vec![
                par("TSUBA_AGENTES", AGENTES),
                par("TSUBA_BIN", MACOS),
                par("TSUBA_PLUGIN", PLUGIN),
            ]
        );
    }
}
