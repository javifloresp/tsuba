//! Dónde está `paneles/` («lo que Tsuba pone en sus paneles»: el plugin `tsuba` de Claude Code y el arranque de zsh)
//! y las variables con que cada panel lo encuentra. Lo comparten la app y `tsuba-agentes`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// La ruta de `tsuba-agentes`, en el entorno de cada panel.
pub const AGENTES_ENV: &str = "TSUBA_AGENTES";
/// La carpeta de los binarios de Tsuba (la de `tsuba-agentes`), en el entorno de cada panel y al frente de su `PATH`.
pub const BIN_ENV: &str = "TSUBA_BIN";
/// La carpeta del plugin `tsuba` (`<paneles>/tsuba`), en el entorno de cada panel.
pub const PLUGIN_ENV: &str = "TSUBA_PLUGIN";
/// El `ZDOTDIR` que traía la app, en el entorno de los paneles con zsh: el `.zshenv` de Tsuba (`paneles/zsh`) lo
/// devuelve antes de cargar lo de la persona; sin esta variable, quita `ZDOTDIR` (no lo traía).
pub const ZDOTDIR_ENV: &str = "TSUBA_ZDOTDIR";
/// Las carpetas de plugins que Claude Code carga solo en esa sesión (desde 2.1.280).
pub const PLUGIN_DIRS_ENV: &str = "CLAUDE_CODE_PLUGIN_DIRS";
/// La versión mínima de Claude Code que carga el plugin por `CLAUDE_CODE_PLUGIN_DIRS`.
pub const CLAUDE_MINIMO: (u32, u32, u32) = (2, 1, 280);

/// El plugin, dentro de `paneles/`.
const PLUGIN: &str = "tsuba";

/// La carpeta `paneles` de esta build: `<bin>/../Resources/paneles` (dentro de `Tsuba.app`), `<bin>/paneles` (en Linux,
/// junto a los binarios instalados, como `~/.local/lib/tsuba`) o `<bin>/../../paneles` (una build de `cargo` en el repo,
/// `target/<perfil>`), la primera que tenga `tsuba/.claude-plugin/plugin.json`. `bin` es la carpeta del binario. Lee el
/// disco.
pub fn paneles(bin: &Path) -> Option<PathBuf> {
    let arriba = bin.parent()?;
    [
        Some(arriba.join("Resources").join("paneles")),
        Some(bin.join("paneles")),
        arriba.parent().map(|repo| repo.join("paneles")),
    ]
    .into_iter()
    .flatten()
    .find(|p| {
        p.join(PLUGIN)
            .join(".claude-plugin")
            .join("plugin.json")
            .is_file()
    })
}

/// `nuestra` y las de `antes` (el valor que ya traía el entorno), sin repetir y sin vacías, unidas con el separador
/// de Claude Code. `None` si `nuestra` no se puede escribir así (lleva el separador): entonces la variable no se toca,
/// ni vacía ni con otro valor.
///
/// El separador es el de `PATH` (`:` en macOS y Linux): verificado el 16-dic con Claude Code 2.1.347 y
/// `claude plugin list` en una carpeta temporal. Con `/a:/b` carga los dos plugins; con `/a,/b` o `/a;/b` busca una
/// sola carpeta con ese nombre y no la encuentra. Las vacías (`/a::/b`) y las repetidas se ignoran.
pub fn plugin_dirs(nuestra: &Path, antes: Option<&OsStr>) -> Option<OsString> {
    let mut dirs = vec![nuestra.to_path_buf()];
    for dir in antes.map(std::env::split_paths).into_iter().flatten() {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(&dirs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una carpeta temporal vacía, propia de la prueba.
    fn carpeta(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tsuba-plugin-paneles-{}-{nombre}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `paneles/tsuba/.claude-plugin/plugin.json` dentro de `paneles`.
    fn con_plugin(paneles: &Path) {
        let dir = paneles.join("tsuba").join(".claude-plugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), r#"{"name":"tsuba"}"#).unwrap();
    }

    #[test]
    fn paneles_is_found_beside_the_app_or_the_build() {
        // La app: Tsuba.app/Contents/{MacOS, Resources/paneles}.
        let t = carpeta("app");
        let contents = t.join("Tsuba.app").join("Contents");
        let macos = contents.join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let recursos = contents.join("Resources").join("paneles");
        assert_eq!(paneles(&macos), None, "sin plugin.json");
        std::fs::create_dir_all(recursos.join("tsuba")).unwrap();
        assert_eq!(paneles(&macos), None, "con la carpeta pero sin plugin.json");
        con_plugin(&recursos);
        assert_eq!(paneles(&macos), Some(recursos));

        // Una build en el repo: repo/{target/release, paneles}.
        let t = carpeta("build");
        let release = t.join("repo").join("target").join("release");
        std::fs::create_dir_all(&release).unwrap();
        assert_eq!(paneles(&release), None, "sin plugin.json");
        let repo = t.join("repo").join("paneles");
        con_plugin(&repo);
        assert_eq!(paneles(&release), Some(repo));

        // Instalada en Linux: ~/.local/lib/tsuba/{tsuba, paneles}.
        let t = carpeta("linux");
        let lib = t.join("lib").join("tsuba");
        std::fs::create_dir_all(&lib).unwrap();
        assert_eq!(paneles(&lib), None, "sin plugin.json");
        let junto = lib.join("paneles");
        con_plugin(&junto);
        assert_eq!(paneles(&lib), Some(junto));

        // Sin carpeta de arriba no hay nada que buscar.
        assert_eq!(paneles(Path::new("/")), None);
    }

    #[test]
    fn plugin_dirs_adds_ours_once() {
        let nuestra = Path::new("/Applications/Tsuba.app/Contents/Resources/paneles/tsuba");
        let n = nuestra.display().to_string();
        let de = |antes: Option<&str>| {
            plugin_dirs(nuestra, antes.map(OsStr::new))
                .unwrap()
                .into_string()
                .unwrap()
        };
        assert_eq!(de(None), n);
        assert_eq!(de(Some("")), n);
        assert_eq!(de(Some("/a")), format!("{n}:/a"));
        assert_eq!(de(Some("/a:/b")), format!("{n}:/a:/b"));
        assert_eq!(de(Some(&format!("/a:{n}:/b"))), format!("{n}:/a:/b"));
        assert_eq!(de(Some(&n)), n);
        assert_eq!(de(Some("/a::/b:/a")), format!("{n}:/a:/b"));
        // La nuestra con el separador no se puede escribir: la variable no se toca, ni vacía ni con lo de la persona.
        assert_eq!(
            plugin_dirs(Path::new("/x:y/tsuba"), Some(OsStr::new("/a"))),
            None
        );
        assert_eq!(plugin_dirs(Path::new("/x:y/tsuba"), None), None);
    }
}
