//! Los comandos del proyecto, para la sección «Comandos» del panel: los que se leen de sus archivos (`Cargo.toml`,
//! `package.json`, `composer.json`, el `justfile`, el `Makefile` y el README). Un clic en uno lo escribe, sin Enter, en
//! una pestaña nueva del proyecto (`App::abrir_con_texto`): nada se ejecuta solo.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

/// Lo más que se lee de cada archivo; uno más grande no aporta nada.
const MAX_BYTES: u64 = 256 * 1024;
/// Lo más que se lista entre todos los archivos, y lo más que aporta el README.
const MAX: usize = 12;
const MAX_README: usize = 6;
/// Lo más que mide una nota, en caracteres.
const MAX_NOTA: usize = 80;
/// Los lenguajes de los bloques del README que se leen, y los de una sesión de consola (solo cuentan las líneas con
/// `$ `).
const SHELLS: [&str; 4] = ["sh", "bash", "shell", "zsh"];
const CONSOLAS: [&str; 2] = ["console", "shell-session"];
/// Los controles bidireccionales y de formato que `char::is_control` deja pasar: invisibles, voltean lo que se ve sin
/// cambiar lo que se ejecuta.
const BIDI: [char; 12] = [
    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// Lo que saca las líneas de uno de los archivos de la raíz.
type Lector = fn(&Path) -> Vec<String>;

/// Un comando y el archivo de donde salió: "Cargo.toml", "package.json", "composer.json", "justfile", "Makefile" o
/// "README".
#[derive(Clone, Debug, PartialEq)]
pub struct Comando {
    pub linea: String,
    pub fuente: &'static str,
    /// Lo que dice de él el README: lo que va tras un ` #` en su línea.
    pub nota: Option<String>,
}

/// Los comandos de `root`, en este orden: `Cargo.toml`, `package.json`, `composer.json`, el `justfile`, el `Makefile` y
/// el README (a lo más `MAX_README`). A lo más `MAX`, sin repetir, y solo los que se pueden escribir (`escribible`). De
/// uno repetido queda el primero, que toma la nota si no tenía, aunque la lista ya esté llena. Un archivo que no es
/// UTF-8, no se entiende o pasa de `MAX_BYTES` no aporta nada. Lee archivos: corre en el hilo de
/// `panel_proyecto::leer`, nunca en el de la interfaz.
pub fn leer(root: &Path) -> Vec<Comando> {
    let mut comandos: Vec<Comando> = Vec::new();
    let fuentes: [(&'static str, Lector, usize); 6] = [
        ("Cargo.toml", cargo, MAX),
        ("package.json", paquete, MAX),
        ("composer.json", composer, MAX),
        ("justfile", just, MAX),
        ("Makefile", make, MAX),
        ("README", readme, MAX_README),
    ];
    for (fuente, de, tope) in fuentes {
        let mut puestos = 0;
        for linea in de(root) {
            let (linea, nota) = partir(&linea);
            if let Some(ya) = comandos.iter_mut().find(|c| c.linea == linea) {
                ya.nota = ya.nota.take().or(nota);
                continue;
            }
            let lleno = comandos.len() == MAX || puestos == tope;
            if lleno || linea.is_empty() || !escribible(linea) {
                continue;
            }
            comandos.push(Comando {
                linea: linea.to_owned(),
                fuente,
                nota,
            });
            puestos += 1;
        }
    }
    comandos
}

/// Si `texto` se puede escribir en una terminal: sin ningún carácter de control (`char::is_control`: los de menos de
/// 0x20, 0x7f y los C1) ni los bidireccionales y de formato (`BIDI`). Un `\r` o un `\n` lo ejecutarían, una secuencia
/// de escape movería la terminal, y un control bidireccional haría que lo que se ve no sea lo que se escribe.
pub fn escribible(texto: &str) -> bool {
    !texto.chars().any(|c| c.is_control() || BIDI.contains(&c))
}

/// Por dónde va una línea que se lee como la shell, para saber dónde empieza su comentario.
struct Lectura {
    /// La comilla abierta.
    comilla: Option<char>,
    /// Lo que sigue empieza una palabra.
    empieza: bool,
    /// Ya pasó por un `$(`, un acento grave o un `$'`: lo de adentro tiene sus propias comillas y no se lee.
    enredada: bool,
}

impl Lectura {
    fn nueva() -> Lectura {
        Lectura {
            comilla: None,
            empieza: true,
            enredada: false,
        }
    }

    /// Sigue con `texto` y dice dónde empieza su comentario: el primer `#` que empieza una palabra fuera de comillas.
    /// En una línea enredada no se sabe: ninguno.
    fn comentario(&mut self, texto: &str) -> Option<usize> {
        let mut letras = texto.char_indices().peekable();
        while let Some((i, c)) = letras.next() {
            if self.enredada {
                return None;
            }
            match (self.comilla, c) {
                // Entre comillas simples, todo va tal cual.
                (Some('\''), _) => {
                    if c == '\'' {
                        self.comilla = None;
                    }
                }
                // Lo que sigue a un `\` también.
                (_, '\\') => _ = letras.next(),
                (_, '`') => self.enredada = true,
                (_, '$') => {
                    self.enredada = matches!(letras.peek(), Some((_, '(' | '\'')));
                }
                (Some(_), '"') => self.comilla = None,
                (None, '"' | '\'') => self.comilla = Some(c),
                (None, '#') if self.empieza => return Some(i),
                _ => {}
            }
            self.empieza = self.comilla.is_none() && c.is_whitespace();
        }
        None
    }
}

/// `linea` partida en el comando y su nota, lo que dice su comentario.
fn partir(linea: &str) -> (&str, Option<String>) {
    match Lectura::nueva().comentario(linea) {
        Some(i) => (linea[..i].trim_end(), nota(&linea[i..])),
        None => (linea, None),
    }
}

/// El texto de un comentario, sin sus `#`, para mostrarlo: en una línea, sin controles ni bidireccionales, y cortado a
/// `MAX_NOTA` con «…». `None` si no dice nada.
fn nota(comentario: &str) -> Option<String> {
    let limpio: String = comentario
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_whitespace() || !(c.is_control() || BIDI.contains(c)))
        .collect();
    let mut nota = limpio.split_whitespace().collect::<Vec<_>>().join(" ");
    if nota.chars().count() > MAX_NOTA {
        nota = nota.chars().take(MAX_NOTA - 1).collect();
        nota.push('…');
    }
    (!nota.is_empty()).then_some(nota)
}

/// `a` tal cual si solo trae `[A-Za-z0-9_./:=@%+,-]`; si no, entre comillas simples, con `'` escrita `'\''`. Así la
/// shell lo lee como una sola palabra, sin expandir nada.
pub(crate) fn comillas(a: &str) -> String {
    let llano = |c: char| c.is_ascii_alphanumeric() || "_./:=@%+,-".contains(c);
    if !a.is_empty() && a.chars().all(llano) {
        a.to_owned()
    } else {
        format!("'{}'", a.replace('\'', "'\\''"))
    }
}

/// El texto de `path`, si es un archivo de verdad de a lo más `MAX_BYTES` y es UTF-8. Un FIFO, una terminal o un
/// dispositivo no se abren: abrir un FIFO espera a quien escriba, y el hilo del panel se quedaría ahí.
fn texto(path: &Path) -> Option<String> {
    if !std::fs::metadata(path).ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// El primero de `nombres` que se puede leer en `root`.
fn primero(root: &Path, nombres: &[&str]) -> Option<String> {
    nombres.iter().find_map(|n| texto(&root.join(n)))
}

/// Con `[workspace]`, las pruebas, el build y clippy de todo el workspace; sin él, las pruebas, el build y, si hay
/// `src/main.rs`, `cargo run`.
fn cargo(root: &Path) -> Vec<String> {
    let Some(manifiesto) =
        texto(&root.join("Cargo.toml")).and_then(|t| toml::from_str::<toml::Table>(&t).ok())
    else {
        return Vec::new();
    };
    let lineas: &[&str] = if manifiesto.contains_key("workspace") {
        &[
            "cargo test --workspace",
            "cargo build --workspace",
            "cargo clippy --workspace --all-targets",
        ]
    } else if root.join("src/main.rs").is_file() {
        &["cargo test", "cargo build", "cargo run"]
    } else {
        &["cargo test", "cargo build"]
    };
    lineas.iter().map(|l| (*l).to_owned()).collect()
}

/// Los nombres de `scripts`, en el orden del archivo (un `serde_json::Map` los ordenaría).
#[derive(Default)]
struct Claves(Vec<String>);

impl<'de> Deserialize<'de> for Claves {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Claves, D::Error> {
        struct EnOrden;
        impl<'de> Visitor<'de> for EnOrden {
            type Value = Claves;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("un objeto")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Claves, A::Error> {
                let mut claves = Vec::new();
                while let Some((clave, IgnoredAny)) = map.next_entry::<String, IgnoredAny>()? {
                    claves.push(clave);
                }
                Ok(Claves(claves))
            }
        }
        d.deserialize_map(EnOrden)
    }
}

/// Lo que se lee de un `package.json` o un `composer.json`.
#[derive(Deserialize)]
struct Paquete {
    #[serde(default)]
    scripts: Claves,
}

/// Los scripts de `archivo`, un JSON de la raíz.
fn scripts(root: &Path, archivo: &str) -> Vec<String> {
    texto(&root.join(archivo))
        .and_then(|t| serde_json::from_str::<Paquete>(&t).ok())
        .map(|p| p.scripts.0)
        .unwrap_or_default()
}

/// `<pm> run <script>` de cada script, con el gestor que dice el lock y el nombre entre comillas si hace falta
/// (`comillas`): lo que se hace clic es un solo script.
fn paquete(root: &Path) -> Vec<String> {
    let hay = |lock: &str| root.join(lock).exists();
    let pm = if hay("bun.lock") || hay("bun.lockb") {
        "bun"
    } else if hay("pnpm-lock.yaml") {
        "pnpm"
    } else if hay("yarn.lock") {
        "yarn"
    } else {
        "npm"
    };
    scripts(root, "package.json")
        .into_iter()
        .map(|s| format!("{pm} run {}", comillas(&s)))
        .collect()
}

/// `composer run <script>` de cada script de `composer.json`, como los de `package.json`. Sin los ganchos (`pre-*` y
/// `post-*`): los corre Composer, no una persona.
fn composer(root: &Path) -> Vec<String> {
    scripts(root, "composer.json")
        .into_iter()
        .filter(|s| !s.starts_with("pre-") && !s.starts_with("post-"))
        .map(|s| format!("composer run {}", comillas(&s)))
        .collect()
}

/// Lo que mide el nombre al principio de `l`: una letra ASCII y lo que siga de `sigue`. `None` si no empieza con letra.
fn nombre(l: &str, sigue: impl Fn(char) -> bool) -> Option<usize> {
    if !l.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(l.find(|c: char| !sigue(c)).unwrap_or(l.len()))
}

/// `just <receta>` de cada receta: un nombre al principio de la línea, sus argumentos si tiene y `:` (no `:=`), sin
/// las que llevan `[private]` antes. Las que empiezan con `_` no empiezan con letra.
fn just(root: &Path) -> Vec<String> {
    let Some(t) = primero(root, &["justfile", "Justfile"]) else {
        return Vec::new();
    };
    let mut recetas = Vec::new();
    let mut privada = false;
    for l in t.lines() {
        if let Some(atributos) = l
            .strip_prefix('[')
            .and_then(|r| r.trim_end().strip_suffix(']'))
        {
            privada |= atributos.split(',').any(|a| a.trim() == "private");
            continue;
        }
        if let Some(receta) = receta(l)
            && !privada
        {
            recetas.push(format!("just {receta}"));
        }
        privada = false;
    }
    recetas
}

/// El nombre de la receta de `l`, si es una: tras el nombre, un espacio o `:`, y el primer `:` fuera de comillas no
/// va seguido de `=` (eso es una variable, un `alias` o un `set`).
fn receta(l: &str) -> Option<&str> {
    let n = nombre(l, |c| c.is_ascii_alphanumeric() || c == '_' || c == '-')?;
    let (nombre, resto) = l.split_at(n);
    if !resto.starts_with([':', ' ', '\t']) {
        return None;
    }
    let mut comilla = None;
    for (i, c) in resto.char_indices() {
        match (comilla, c) {
            (Some(q), c) if c == q => comilla = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => comilla = Some(c),
            (None, ':') => return (!resto[i + 1..].starts_with('=')).then_some(nombre),
            _ => {}
        }
    }
    None
}

/// `make <objetivo>` de cada línea que empieza con un nombre y `:`, sin `=` (variables) ni `%` (patrones). Los que
/// empiezan con `.` (`.PHONY`) no empiezan con letra.
fn make(root: &Path) -> Vec<String> {
    let Some(t) = texto(&root.join("Makefile")) else {
        return Vec::new();
    };
    t.lines()
        .filter(|l| !l.contains(['=', '%']))
        .filter_map(|l| {
            let n = nombre(l, |c| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')
            })?;
            l[n..].starts_with(':').then(|| format!("make {}", &l[..n]))
        })
        .collect()
}

/// Las líneas de los bloques con cerca y lenguaje de shell (`SHELLS` o `CONSOLAS`, la primera palabra entera tras la
/// cerca): las no vacías que no empiezan con `#`, sin un `$ ` al principio; en una consola, solo las que lo traen. Una
/// que termina en `\` sigue en la siguiente, salvo que ese `\` sea de un comentario. Llevan su comentario: lo separa
/// `leer`.
fn readme(root: &Path) -> Vec<String> {
    let Some(t) = primero(root, &["README.md", "readme.md"]) else {
        return Vec::new();
    };
    let mut lineas = Vec::new();
    // Dentro de un bloque con cerca: `Some(Some(console))` si es de shell, `Some(None)` si es de otro lenguaje.
    let mut bloque: Option<Option<bool>> = None;
    let mut sigue: Option<String> = None;
    let mut lectura = Lectura::nueva();
    for l in t.lines() {
        let l = l.trim();
        if let Some(info) = l.strip_prefix("```") {
            match bloque.take() {
                // Se cierra: lo que esperaba su siguiente línea queda como está.
                Some(console) => {
                    if let (Some(console), Some(cola)) = (console, sigue.take()) {
                        lineas.extend(comando(&cola, console));
                    }
                }
                None => {
                    let lenguaje = info
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let lenguaje = lenguaje.as_str();
                    bloque = Some(if SHELLS.contains(&lenguaje) {
                        Some(false)
                    } else if CONSOLAS.contains(&lenguaje) {
                        Some(true)
                    } else {
                        None
                    });
                }
            }
            continue;
        }
        let Some(Some(console)) = bloque else {
            continue;
        };
        let linea = match sigue.take() {
            Some(antes) => {
                // El espacio que une las dos.
                lectura.comentario(" ");
                format!("{antes} {l}")
            }
            None => {
                lectura = Lectura::nueva();
                l.to_owned()
            }
        };
        let comenta = lectura.comentario(l).is_some();
        match linea.strip_suffix('\\').filter(|_| !comenta) {
            Some(antes) => sigue = Some(antes.trim_end().to_owned()),
            None => lineas.extend(comando(&linea, console)),
        }
    }
    lineas
}

/// La línea de un bloque de shell como comando: sin el `$ ` del principio; en una consola, solo si lo trae. Vacía o
/// comentario (`#`), ninguno.
fn comando(linea: &str, console: bool) -> Option<String> {
    let linea = match linea.strip_prefix("$ ") {
        Some(sin) => sin,
        None if console => return None,
        None => linea,
    };
    let linea = linea.trim();
    (!linea.is_empty() && !linea.starts_with('#')).then(|| linea.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Instant;

    use super::*;
    use crate::proyecto::tests::TempDir;

    fn lineas(comandos: &[Comando]) -> Vec<&str> {
        comandos.iter().map(|c| c.linea.as_str()).collect()
    }

    #[test]
    fn a_workspace_gives_workspace_commands() {
        let tmp = TempDir::new();
        let root = tmp.dir("ws");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        let comandos = leer(&root);
        assert_eq!(
            comandos.first(),
            Some(&Comando {
                linea: "cargo test --workspace".into(),
                fuente: "Cargo.toml",
                nota: None,
            })
        );
        assert_eq!(
            lineas(&comandos),
            [
                "cargo test --workspace",
                "cargo build --workspace",
                "cargo clippy --workspace --all-targets",
            ]
        );
        // Un crate solo: sin `--workspace`, y `cargo run` si tiene `src/main.rs`.
        let solo = tmp.dir("solo");
        fs::write(solo.join("Cargo.toml"), "[package]\nname = \"solo\"\n").unwrap();
        assert_eq!(lineas(&leer(&solo)), ["cargo test", "cargo build"]);
        fs::create_dir_all(solo.join("src")).unwrap();
        fs::write(solo.join("src/main.rs"), "fn main() {}\n").unwrap();
        assert_eq!(
            lineas(&leer(&solo)),
            ["cargo test", "cargo build", "cargo run"]
        );
        // Un `Cargo.toml` que no se entiende no aporta nada.
        fs::write(solo.join("Cargo.toml"), "[package\nname = ").unwrap();
        assert!(leer(&solo).is_empty());
    }

    #[test]
    fn scripts_use_the_lockfile_manager() {
        let tmp = TempDir::new();
        let root = tmp.dir("web");
        fs::write(
            root.join("package.json"),
            r#"{"name": "web", "scripts": {"dev": "vite", "build": "vite build"}}"#,
        )
        .unwrap();
        // Sin lock, npm; en el orden del archivo.
        assert_eq!(lineas(&leer(&root)), ["npm run dev", "npm run build"]);
        fs::write(root.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
        let comandos = leer(&root);
        assert_eq!(lineas(&comandos), ["pnpm run dev", "pnpm run build"]);
        assert!(comandos.iter().all(|c| c.fuente == "package.json"));
        fs::remove_file(root.join("pnpm-lock.yaml")).unwrap();
        fs::write(root.join("yarn.lock"), "").unwrap();
        assert_eq!(lineas(&leer(&root))[0], "yarn run dev");
        fs::write(root.join("bun.lockb"), "").unwrap();
        assert_eq!(lineas(&leer(&root))[0], "bun run dev");
        // Sin `scripts`, nada.
        fs::write(root.join("package.json"), r#"{"name": "web"}"#).unwrap();
        assert!(leer(&root).is_empty());
    }

    #[test]
    fn just_and_make_targets() {
        let tmp = TempDir::new();
        let root = tmp.dir("tareas");
        fs::write(
            root.join("justfile"),
            "v := 1\nset shell := [\"zsh\", \"-c\"]\nalias t := test\n\n# Las pruebas.\ntest:\n    cargo test\n\
             _x:\n    echo x\n[private]\noculta:\n    echo\nlanzar target=\"debug\" *args: test\n    echo {{target}}\n",
        )
        .unwrap();
        fs::write(
            root.join("Makefile"),
            ".PHONY: all\nCC = cc\nall: main.o\n\tcc -o main main.o\n%.o: %.c\n\tcc -c $<\nCFLAGS := -O2\n",
        )
        .unwrap();
        let comandos = leer(&root);
        assert_eq!(
            comandos,
            [
                Comando {
                    linea: "just test".into(),
                    fuente: "justfile",
                    nota: None,
                },
                Comando {
                    linea: "just lanzar".into(),
                    fuente: "justfile",
                    nota: None,
                },
                Comando {
                    linea: "make all".into(),
                    fuente: "Makefile",
                    nota: None,
                },
            ]
        );
        // `Justfile` también vale.
        fs::remove_file(root.join("justfile")).unwrap();
        fs::write(root.join("Justfile"), "build:\n    cargo build\n").unwrap();
        assert_eq!(lineas(&leer(&root)), ["just build", "make all"]);
    }

    #[test]
    fn readme_shell_blocks() {
        let tmp = TempDir::new();
        let root = tmp.dir("leeme");
        fs::write(
            root.join("README.md"),
            "# Proyecto\n\n```rust\nfn main() {}\n```\n\n```sh\n# comentario\n$ cargo zigbuild \\\n    --release\n\n\
             cargo install --path .\n```\n\n```console\n$ just test\nrunning 3 tests\n```\n\n    $ indentado\n",
        )
        .unwrap();
        let comandos = leer(&root);
        assert_eq!(
            lineas(&comandos),
            [
                "cargo zigbuild --release",
                "cargo install --path .",
                "just test"
            ]
        );
        assert!(comandos.iter().all(|c| c.fuente == "README"));
        // Una salida de `console` que termina en `\` justo antes de cerrar el bloque sigue sin contar.
        fs::write(
            root.join("README.md"),
            "```console\n$ make \\\n  all\nsalida \\\n```\n",
        )
        .unwrap();
        assert_eq!(lineas(&leer(&root)), ["make all"]);
        // A lo más 6 del README.
        let muchos: String = (0..10).map(|i| format!("echo {i}\n")).collect();
        fs::write(root.join("README.md"), format!("```bash\n{muchos}```\n")).unwrap();
        assert_eq!(leer(&root).len(), 6);
    }

    #[test]
    fn the_sources_go_in_order_without_repeats() {
        let tmp = TempDir::new();
        let root = tmp.dir("todo");
        fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(root.join("Makefile"), "all:\n\techo\n").unwrap();
        fs::write(
            root.join("README.md"),
            "```sh\ncargo test --workspace\nmake all\nls\n```\n",
        )
        .unwrap();
        let comandos = leer(&root);
        let vistos: Vec<(&str, &str)> = comandos
            .iter()
            .map(|c| (c.linea.as_str(), c.fuente))
            .collect();
        assert_eq!(
            vistos,
            [
                ("cargo test --workspace", "Cargo.toml"),
                ("cargo build --workspace", "Cargo.toml"),
                ("cargo clippy --workspace --all-targets", "Cargo.toml"),
                ("make all", "Makefile"),
                ("ls", "README"),
            ]
        );
    }

    /// El README de `root`, con un solo bloque de shell.
    fn con_readme(root: &Path, bloque: &str) -> Vec<(String, Option<String>)> {
        fs::write(root.join("README.md"), format!("```sh\n{bloque}\n```\n")).unwrap();
        leer(root).into_iter().map(|c| (c.linea, c.nota)).collect()
    }

    #[test]
    fn a_readme_comment_is_the_note() {
        let tmp = TempDir::new();
        let root = tmp.dir("notas");
        let casos: [(&str, &str, Option<&str>); 11] = [
            (
                "$ cargo build --release      # la app",
                "cargo build --release",
                Some("la app"),
            ),
            ("ls\t## dos gatos", "ls", Some("dos gatos")),
            ("ls # uno # dos", "ls", Some("uno # dos")),
            // Dentro de comillas, o sin un espacio antes, no es un comentario.
            ("echo \"#1\"", "echo \"#1\"", None),
            ("echo \"a #1\"", "echo \"a #1\"", None),
            ("echo 'it # x'", "echo 'it # x'", None),
            ("echo \"a\\\" # b\"", "echo \"a\\\" # b\"", None),
            ("echo a#b", "echo a#b", None),
            ("echo \\ #b", "echo \\ #b", None),
            ("echo \"#1\" # la nota", "echo \"#1\"", Some("la nota")),
            // Un comentario vacío no es una nota.
            ("ls #", "ls", None),
        ];
        for (linea, comando, nota) in casos {
            assert_eq!(
                con_readme(&root, linea),
                [(comando.to_owned(), nota.map(str::to_owned))],
                "{linea}"
            );
        }
        // Un comentario que termina en `\` no sigue en la siguiente línea, como en la shell.
        assert_eq!(
            con_readme(&root, "ls # en c:\\\npwd"),
            [
                ("ls".to_owned(), Some("en c:\\".to_owned())),
                ("pwd".to_owned(), None)
            ]
        );
    }

    #[test]
    fn a_comment_is_found_in_the_joined_line() {
        let tmp = TempDir::new();
        let root = tmp.dir("unidas");
        // La comilla que cierra en la segunda línea: lo que sigue es un comentario, y `pwd` es otro comando.
        assert_eq!(
            con_readme(&root, "echo 'a \\\nb' # nota \\\npwd"),
            [
                ("echo 'a b'".to_owned(), Some("nota \\".to_owned())),
                ("pwd".to_owned(), None)
            ]
        );
        // El `#` sigue dentro de las comillas que abrió la primera.
        assert_eq!(
            con_readme(&root, "echo \"a \\\nb # c\" \\\n-x"),
            [("echo \"a b # c\" -x".to_owned(), None)]
        );
    }

    #[test]
    fn a_line_that_is_hard_to_read_is_not_split() {
        let tmp = TempDir::new();
        let root = tmp.dir("enteras");
        for linea in [
            "echo \"$(echo \"a # b\")\"",
            "echo $(date) # hoy",
            "echo `date` # hoy",
            "echo \"`echo \"a # b\"`\"",
            "echo $'it\\'s # x'",
        ] {
            assert_eq!(
                con_readme(&root, linea),
                [(linea.to_owned(), None)],
                "{linea}"
            );
        }
        // Entre comillas simples o tras un `\`, son letras como cualquier otra.
        for (linea, comando) in [
            ("awk '{print $(NF)}' # el último", "awk '{print $(NF)}'"),
            ("echo \\`x # el último", "echo \\`x"),
        ] {
            assert_eq!(
                con_readme(&root, linea),
                [(comando.to_owned(), Some("el último".to_owned()))],
                "{linea}"
            );
        }
    }

    #[test]
    fn a_note_is_not_trusted() {
        let tmp = TempDir::new();
        let root = tmp.dir("nota-rara");
        // Sin controles ni bidireccionales, y en una sola línea; el comando se queda.
        assert_eq!(
            con_readme(&root, "ls # a\u{1b}[31m\u{202e}b\t \u{2028}c"),
            [("ls".to_owned(), Some("a[31mb c".to_owned()))]
        );
        // Cortada, en un límite de carácter.
        let larga = con_readme(&root, &format!("ls # {}", "ñ".repeat(500)));
        let nota = larga[0].1.as_deref().unwrap();
        assert_eq!(nota.chars().count(), MAX_NOTA);
        assert!(nota.ends_with("ñ…"), "{nota}");
    }

    #[test]
    fn a_repeated_command_takes_the_note() {
        let tmp = TempDir::new();
        let root = tmp.dir("repetidos");
        let scripts: Vec<String> = (0..MAX).map(|i| format!("\"s{i}\": \"x\"")).collect();
        fs::write(
            root.join("package.json"),
            format!("{{\"scripts\": {{{}}}}}", scripts.join(", ")),
        )
        .unwrap();
        fs::write(
            root.join("README.md"),
            "```sh\nnpm run s1\nnpm run s1 # el uno\nnpm run s1 # otra vez\nls # no cabe\nnpm run s11 # el once\n```\n",
        )
        .unwrap();
        // El primero se queda, en su lugar y con su fuente, aunque la lista ya esté llena; y con la primera nota.
        let comandos = leer(&root);
        assert_eq!(comandos.len(), MAX);
        assert!(comandos.iter().all(|c| c.fuente == "package.json"));
        let notas: Vec<(&str, &str)> = comandos
            .iter()
            .filter_map(|c| Some((c.linea.as_str(), c.nota.as_deref()?)))
            .collect();
        assert_eq!(
            notas,
            [("npm run s1", "el uno"), ("npm run s11", "el once")]
        );
    }

    #[test]
    fn composer_scripts_are_listed() {
        let tmp = TempDir::new();
        let root = tmp.dir("php");
        fs::write(
            root.join("composer.json"),
            r#"{"name": "x/y", "scripts": {"test": "pest", "pint:test": ["@php a", "b"], "a b": "x",
                "post-autoload-dump": ["x"], "pre-install-cmd": "y", "check": "x"}}"#,
        )
        .unwrap();
        fs::write(root.join("package.json"), r#"{"scripts": {"dev": "vite"}}"#).unwrap();
        fs::write(root.join("justfile"), "test:\n    x\n").unwrap();
        let comandos = leer(&root);
        let vistos: Vec<(&str, &str)> = comandos
            .iter()
            .map(|c| (c.linea.as_str(), c.fuente))
            .collect();
        // En el orden del archivo, después de `package.json`, y sin los ganchos de Composer.
        assert_eq!(
            vistos,
            [
                ("npm run dev", "package.json"),
                ("composer run test", "composer.json"),
                ("composer run pint:test", "composer.json"),
                ("composer run 'a b'", "composer.json"),
                ("composer run check", "composer.json"),
                ("just test", "justfile"),
            ]
        );
        // Uno roto, o con otra forma, no aporta nada.
        for roto in ["{\"scripts\": ", r#"{"scripts": []}"#, "[]"] {
            fs::write(root.join("composer.json"), roto).unwrap();
            assert_eq!(lineas(&leer(&root)), ["npm run dev", "just test"], "{roto}");
        }
    }

    #[test]
    fn huge_or_broken_files_are_capped() {
        let tmp = TempDir::new();
        // Cada caso en su carpeta: ninguno le quita lugar a otro, y cada uno puede fallar solo.
        let leidos = |nombre: &str, archivo: &str, bytes: &[u8]| -> Vec<String> {
            let dir = tmp.dir(nombre);
            fs::write(dir.join(archivo), bytes).unwrap();
            lineas(&leer(&dir)).into_iter().map(str::to_owned).collect()
        };
        let bloque = "```sh\necho hola\n```\n";
        // Un README de 50 MB, lleno de bloques de shell: nada, y rápido. Se mide solo la lectura, no lo que tarda en
        // escribirse el archivo.
        let enorme = tmp.dir("enorme");
        fs::write(
            enorme.join("README.md"),
            bloque.repeat(50 * 1024 * 1024 / bloque.len()),
        )
        .unwrap();
        let antes = Instant::now();
        let de_50_mb: Vec<String> = lineas(&leer(&enorme))
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert!(antes.elapsed().as_secs_f32() < 1.0, "{:?}", antes.elapsed());
        // Un README que pasa de 256 KiB por poco, con un bloque bueno al principio: nada (no se leen sus primeros
        // 256 KiB).
        let mut justo = format!("{bloque}\n");
        while justo.len() as u64 <= MAX_BYTES {
            justo.push_str("Texto del README, sin comandos.\n");
        }
        let de_257_kib = leidos("justo", "README.md", justo.as_bytes());
        // Un Makefile binario, con un objetivo bueno al principio: nada.
        let mut binario = b"all:\n\techo\n".to_vec();
        binario.extend((0..=255u8).cycle().take(64 * 1024));
        let binario = leidos("binario", "Makefile", &binario);
        // Un justfile con una receta buena y un byte que no es UTF-8 en otra línea: nada.
        let no_utf8 = leidos(
            "no-utf8",
            "justfile",
            b"test:\n    cargo test\n\n# caf\xe9\n",
        );
        // Un package.json con 300 scripts: 12 exactos.
        let scripts: Vec<String> = (0..300).map(|i| format!("\"s{i}\": \"x\"")).collect();
        let paquete = format!("{{\"scripts\": {{{}}}}}", scripts.join(", "));
        let trescientos = leidos("scripts", "package.json", paquete.as_bytes());
        let doce: Vec<String> = (0..12).map(|i| format!("npm run s{i}")).collect();
        assert_eq!(
            [
                ("README de 50 MB", de_50_mb),
                ("README de 256 KiB y poco", de_257_kib),
                ("Makefile binario", binario),
                ("justfile sin UTF-8", no_utf8),
                ("300 scripts", trescientos),
            ],
            [
                ("README de 50 MB", vec![]),
                ("README de 256 KiB y poco", vec![]),
                ("Makefile binario", vec![]),
                ("justfile sin UTF-8", vec![]),
                ("300 scripts", doce),
            ]
        );
        // Un FIFO no se abre: el hilo esperaría a quien escriba.
        let fifo = tmp.dir("fifo");
        let ok = std::process::Command::new("mkfifo")
            .arg(fifo.join("Makefile"))
            .status()
            .unwrap();
        assert!(ok.success());
        assert!(leer(&fifo).is_empty());
    }

    #[test]
    fn script_names_are_quoted_as_one_word() {
        let tmp = TempDir::new();
        let root = tmp.dir("comillas");
        fs::write(
            root.join("package.json"),
            r#"{"scripts": {"build:prod": "x", "a b": "x", "x;rm -rf ~": "x", "it's": "x", "$(id)": "x"}}"#,
        )
        .unwrap();
        assert_eq!(
            lineas(&leer(&root)),
            [
                "npm run build:prod",
                "npm run 'a b'",
                "npm run 'x;rm -rf ~'",
                "npm run 'it'\\''s'",
                "npm run '$(id)'",
            ]
        );
    }

    #[test]
    fn bidi_and_format_controls_cannot_be_typed() {
        for c in [
            '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}',
            '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
        ] {
            assert!(!escribible(&format!("ls {c}x")), "{:?}", c);
        }
        // Lo que no es control sí: acentos, emoji, el espacio duro y el guion.
        assert!(escribible("echo café 🦀 a\u{a0}b -x"));
    }

    #[test]
    fn the_fence_language_is_its_whole_first_word() {
        let tmp = TempDir::new();
        let root = tmp.dir("cercas");
        fs::write(
            root.join("README.md"),
            "```sh-foo\necho a\n```\n```bash{.x}\necho b\n```\n```shell-session\n$ echo c\nsalida\n```\n\
             ```sh title=\"x\"\necho d\n```\n```Bash\necho e\n```\n",
        )
        .unwrap();
        assert_eq!(lineas(&leer(&root)), ["echo c", "echo d", "echo e"]);
    }

    #[test]
    fn lines_that_cannot_be_typed_are_not_listed() {
        let tmp = TempDir::new();
        let root = tmp.dir("raro");
        fs::write(
            root.join("package.json"),
            r#"{"scripts": {"a\nb": "x", "c\u001b[2J": "y", "ok": "z"}}"#,
        )
        .unwrap();
        assert_eq!(lineas(&leer(&root)), ["npm run ok"]);
    }
}
