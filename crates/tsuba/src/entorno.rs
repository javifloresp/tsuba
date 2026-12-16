//! Lo que cada panel sabe de Tsuba: dónde está `tsuba-agentes`, su carpeta al frente del `PATH` y, si esta build trae
//! `paneles/`, el plugin `tsuba` de Claude Code en `CLAUDE_CODE_PLUGIN_DIRS`. Se calcula una vez al arrancar la app
//! (`de_la_app`); `App::spawn` solo lo copia, sin tocar el disco.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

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
        // La nuestra al frente y, detrás, el `PATH` de la app sin ella.
        let path = std::iter::once(bin.clone())
            .chain(
                env("PATH")
                    .iter()
                    .flat_map(std::env::split_paths)
                    .filter(|d| *d != bin),
            )
            .collect::<Vec<PathBuf>>();
        let path = std::env::join_paths(&path).unwrap_or_else(|_| bin.clone().into_os_string());
        let texto = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
        let mut vars = vec![
            (AGENTES_ENV.to_owned(), texto(agentes.as_os_str())),
            (BIN_ENV.to_owned(), texto(bin.as_os_str())),
            ("PATH".to_owned(), texto(&path)),
        ];
        if let Some(paneles) = paneles {
            let plugin = paneles.join("tsuba");
            let dirs = tsuba_plugin::plugin_dirs(&plugin, env(PLUGIN_DIRS_ENV).as_deref());
            vars.push((PLUGIN_ENV.to_owned(), texto(plugin.as_os_str())));
            vars.push((PLUGIN_DIRS_ENV.to_owned(), texto(&dirs)));
        }
        Entorno { vars }
    }

    /// Lo calcula al arrancar la app (lee el disco una vez).
    pub(crate) fn de_la_app() -> Entorno {
        let agentes = crate::plugins::find(Path::new("tsuba-agentes"));
        let paneles = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().and_then(tsuba_plugin::paneles));
        Entorno::de(agentes.as_deref(), paneles.as_deref(), &|k| {
            std::env::var_os(k)
        })
    }
}

#[cfg(test)]
mod tests {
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
    }
}
