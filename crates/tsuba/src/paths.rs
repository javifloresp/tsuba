//! La ruta bajo un clic: la palabra de la fila que parece un archivo, como la escriben compiladores y grep
//! (`src/app.rs:42:7`, `./x`, `~/x`, `(a.rs)`, `"a b/c.rs"`), con su línea y su columna. No toca el disco: si el
//! archivo existe lo decide quien la abre (la vista previa).

use std::path::{Path, PathBuf};

use tsuba_term::{Cell, Width};

use crate::md;

/// Una ruta encontrada en una fila.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<u32>,
    pub col: Option<u32>,
    /// La primera y la última columna de la ruta en la fila, con su `:línea:columna`.
    pub span: (u16, u16),
}

/// Lo que corta una palabra, además de los espacios. La comilla invertida y la coma también: `src/a.rs` en markdown,
/// `a.rs,b.rs` en una lista. Y las comillas y paréntesis del español y del chino y el japonés: «src/a.rs», 「a.rs」,
/// （a.rs）(Ruling R14).
const CUTS: &[char] = &[
    '(', ')', '[', ']', '{', '}', '<', '>', '\'', '"', '`', ',', '«', '»', '「', '」', '（', '）',
];
/// Lo que puede rodear una ruta con espacios.
const QUOTES: [&str; 2] = ["\"", "'"];
/// Lo que se quita del final: el punto que cierra la frase, los dos puntos de `a.rs:12:`, los signos de una pregunta
/// o una exclamación (Ruling R14).
const TRAILING: [&str; 6] = [".", ",", ";", ":", "?", "!"];

/// Una celda con texto: el cluster y las columnas que ocupa (la ancha se lleva la de relleno).
struct Unit<'a> {
    text: &'a str,
    first: u16,
    last: u16,
}

/// Cuántos renglones se juntan, arriba y abajo del clic, para leer una dirección partida.
const PARTIDA: usize = 8;

/// Una dirección web de la pantalla y dónde se ve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direccion {
    pub url: String,
    /// Por cada renglón que ocupa: cuál es, y su primera y su última columna.
    pub tramos: Vec<(usize, u16, u16)>,
}

/// La dirección web bajo el mouse en (`col`, `line`), entera aunque siga en el renglón de abajo: un renglón lleno hasta su
/// última columna continúa en el siguiente. La que un programa parte por su cuenta, con margen, se lee hasta donde la
/// cortó.
pub fn url_at(rows: &[&[Cell]], line: usize, col: u16) -> Option<Direccion> {
    let lleno = |i: usize| {
        let ultima = rows[i].last();
        ultima.is_some_and(|c| c.width == Width::Spacer || !c.text.trim().is_empty())
    };
    rows.get(line)?;
    let mut desde = line;
    while desde > 0 && line - desde < PARTIDA && lleno(desde - 1) {
        desde -= 1;
    }
    let mut hasta = line;
    while hasta + 1 < rows.len() && hasta - line < PARTIDA && lleno(hasta) {
        hasta += 1;
    }
    let mut texto = String::new();
    // Dónde empieza en `texto` cada unidad, y dónde se ve.
    let mut donde = Vec::new();
    let mut clic = None;
    for (i, row) in rows.iter().enumerate().take(hasta + 1).skip(desde) {
        for unit in units(row) {
            if i == line && unit.first <= col && col <= unit.last {
                clic = Some(texto.len());
            }
            donde.push((texto.len(), i, unit.first, unit.last));
            texto.push_str(if unit.text.is_empty() { " " } else { unit.text });
        }
    }
    let clic = clic?;
    let mut resto = 0..texto.len();
    while let Some(url) = md::url(&texto, resto.clone()) {
        if url.contains(&clic) {
            let mut tramos: Vec<(usize, u16, u16)> = Vec::new();
            for &(_, i, first, last) in donde.iter().filter(|d| url.contains(&d.0)) {
                match tramos.last_mut() {
                    Some(tramo) if tramo.0 == i => tramo.2 = last,
                    _ => tramos.push((i, first, last)),
                }
            }
            return Some(Direccion {
                url: texto[url].to_owned(),
                tramos,
            });
        }
        if url.start > clic {
            return None;
        }
        resto.start = url.end;
    }
    None
}

/// Las rutas de la fila que caen en `col`, en orden de preferencia, resueltas con `cwd` (si es relativa) y `home`
/// (si empieza con `~/`). Quien las abre prueba en orden y se queda con la primera que existe.
///
/// Dentro de comillas sale primero la cita entera y después la palabra suelta bajo el clic, si es otra y es ruta
/// (`echo "ver src/a.rs ya"`: la cita es una frase y el archivo es la palabra). Fuera de comillas, solo la palabra.
/// Cada una lleva su propio `span` y su `:línea:columna`.
///
/// Un candidato no sale si el clic cae en un espacio, en algo con `://` (una URL), en una unidad de Windows (`C:\x`,
/// que aquí sería la ruta relativa «C»), en lo que queda fuera de la ruta y su `:línea:columna` (el texto que
/// `grep -n` pega detrás), o si la ruta es relativa sin `cwd` o empieza con `~` sin `home`. Sin candidatos, la lista
/// va vacía.
pub fn path_at(row: &[Cell], col: u16, cwd: Option<&Path>, home: Option<&Path>) -> Vec<Target> {
    let units = units(row);
    let Some(at) = units.iter().position(|u| u.first <= col && col <= u.last) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (start, end) in [quoted(&units, at), word(&units, at)].into_iter().flatten() {
        if let Some(t) = read(&units[start..=end], col, cwd, home)
            && !out.contains(&t)
        {
            out.push(t);
        }
    }
    out
}

/// La ruta de un trozo de la fila, con su `:línea:columna`, si el clic en `col` cae en ella.
fn read(mut piece: &[Unit], col: u16, cwd: Option<&Path>, home: Option<&Path>) -> Option<Target> {
    while let Some((last, rest)) = piece.split_last()
        && TRAILING.contains(&last.text)
    {
        piece = rest;
    }
    if piece
        .iter()
        .map(|u| u.text)
        .collect::<String>()
        .contains("://")
    {
        return None;
    }

    // La ruta llega hasta los primeros dos puntos; lo que sigue, si son números, es la línea y la columna.
    let colon = piece.iter().position(|u| u.text == ":");
    let path = &piece[..colon.unwrap_or(piece.len())];
    let first = path.first()?;
    let mut last = path.last()?;
    let (mut line, mut column) = (None, None);
    if let Some(colon) = colon {
        let after = &piece[colon + 1..];
        if let [drive] = path
            && drive.text.len() == 1
            && drive.text.chars().all(|c| c.is_ascii_alphabetic())
            && after
                .first()
                .is_some_and(|u| u.text == "\\" || u.text == "/")
        {
            return None;
        }
        if let Some((n, used)) = number(after) {
            line = Some(n);
            last = &after[used - 1];
            if after.get(used).is_some_and(|u| u.text == ":")
                && let Some((m, used2)) = number(&after[used + 1..])
            {
                column = Some(m);
                last = &after[used + used2];
            }
        }
    }
    if col < first.first || col > last.last {
        return None;
    }

    let text: String = path.iter().map(|u| u.text).collect();
    Some(Target {
        path: resolve(&text, cwd, home)?,
        line,
        col: column,
        span: (first.first, last.last),
    })
}

/// Las celdas con su columna, sin las de relleno: cada una se suma a la ancha que la precede.
fn units(row: &[Cell]) -> Vec<Unit<'_>> {
    let mut out: Vec<Unit> = Vec::with_capacity(row.len());
    for (i, cell) in row.iter().enumerate() {
        let Ok(c) = u16::try_from(i) else { break };
        if cell.width == Width::Spacer {
            if let Some(prev) = out.last_mut() {
                prev.last = c;
            }
            continue;
        }
        out.push(Unit {
            text: &cell.text,
            first: c,
            last: c,
        });
    }
    out
}

fn is_cut(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c.is_whitespace() || CUTS.contains(&c),
        _ => text.chars().all(char::is_whitespace),
    }
}

/// Lo que hay entre las comillas más cercanas a cada lado del clic, si las dos están en el borde de una palabra: el
/// apóstrofo de «can't» no abre nada.
fn quoted(units: &[Unit], at: usize) -> Option<(usize, usize)> {
    let alnum = |i: usize, end: fn(&str) -> Option<char>| {
        units
            .get(i)
            .and_then(|u| end(u.text))
            .is_some_and(char::is_alphanumeric)
    };
    QUOTES.iter().find_map(|q| {
        let open = (0..at).rev().find(|&i| units[i].text == *q)?;
        let close = (at + 1..units.len()).find(|&i| units[i].text == *q)?;
        let opens = open == 0 || !alnum(open - 1, |t| t.chars().next_back());
        let closes = !alnum(close + 1, |t| t.chars().next());
        (opens && closes).then_some((open + 1, close - 1))
    })
}

/// La palabra bajo el clic, entre cortes.
fn word(units: &[Unit], at: usize) -> Option<(usize, usize)> {
    if is_cut(units[at].text) {
        return None;
    }
    let start = units[..at]
        .iter()
        .rposition(|u| is_cut(u.text))
        .map_or(0, |i| i + 1);
    let end = units[at..]
        .iter()
        .position(|u| is_cut(u.text))
        .map_or(units.len() - 1, |i| at + i - 1);
    Some((start, end))
}

/// Los dígitos del principio, si terminan la palabra o los siguen dos puntos: el número y cuántas celdas ocupa.
fn number(units: &[Unit]) -> Option<(u32, usize)> {
    let used = units
        .iter()
        .take_while(|u| u.text.len() == 1 && u.text.as_bytes()[0].is_ascii_digit())
        .count();
    if used == 0 || units.get(used).is_some_and(|u| u.text != ":") {
        return None;
    }
    let digits: String = units[..used].iter().map(|u| u.text).collect();
    Some((digits.parse().ok()?, used))
}

/// La ruta absoluta, sin los `.` de en medio. Unas comillas con solo espacios no son una ruta, y `~otro/x` (la casa
/// de otro usuario) no se adivina.
fn resolve(text: &str, cwd: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let path = if text.trim().is_empty() {
        return None;
    } else if text == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/") {
        home?.join(rest)
    } else if text.starts_with('~') {
        return None;
    } else if Path::new(text).is_absolute() {
        PathBuf::from(text)
    } else {
        cwd?.join(text)
    };
    Some(path.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsuba_term::{Attrs, HUESO};

    fn cell(text: &str, width: Width) -> Cell {
        Cell {
            text: text.into(),
            fg: HUESO.fg,
            bg: None,
            attrs: Attrs::default(),
            width,
            selected: false,
        }
    }

    /// Una fila escrita: los ideogramas (desde U+2E80) ocupan dos columnas, la segunda de relleno.
    fn row(s: &str) -> Vec<Cell> {
        let mut out = Vec::new();
        for c in s.chars() {
            if c >= '\u{2E80}' {
                out.push(cell(&c.to_string(), Width::Wide));
                out.push(cell("", Width::Spacer));
            } else {
                out.push(cell(&c.to_string(), Width::Narrow));
            }
        }
        out
    }

    /// La columna de la primera aparición de `needle` en una fila sin caracteres anchos.
    fn at(s: &str, needle: &str) -> u16 {
        s.find(needle).expect("está en la fila") as u16
    }

    const R: &str = "/r";
    const H: &str = "/h";

    fn all(s: &str, col: u16) -> Vec<Target> {
        path_at(&row(s), col, Some(Path::new(R)), Some(Path::new(H)))
    }

    /// El único candidato: fuera de comillas no hay más que uno.
    fn find(s: &str, col: u16) -> Option<Target> {
        let mut found = all(s, col);
        assert!(found.len() <= 1, "{s:?} en {col}: {found:?}");
        found.pop()
    }

    fn target(path: &str, line: Option<u32>, col: Option<u32>, span: (u16, u16)) -> Target {
        Target {
            path: path.into(),
            line,
            col,
            span,
        }
    }

    #[test]
    fn path_at_reads_real_output() {
        let s = "error: src/app.rs:42:7: no";
        assert_eq!(
            find(s, at(s, "pp")),
            Some(target("/r/src/app.rs", Some(42), Some(7), (7, 21)))
        );

        let s = "(./x/y.md)";
        assert_eq!(find(s, 4).map(|t| t.path), Some("/r/x/y.md".into()));

        let s = "~/notas.md.";
        assert_eq!(find(s, 3), Some(target("/h/notas.md", None, None, (0, 9))));

        let s = "a.rs:12:";
        assert_eq!(find(s, 0), Some(target("/r/a.rs", Some(12), None, (0, 6))));

        let s = "\"a b/c.rs\"";
        assert_eq!(
            all(s, at(s, "b")),
            [
                target("/r/a b/c.rs", None, None, (1, 8)),
                target("/r/b/c.rs", None, None, (3, 8)),
            ]
        );

        // 界 ocupa las columnas 0 y 1: la «a» de a.rs cae en la 7.
        let s = "界 src/a.rs";
        assert_eq!(find(s, 7), Some(target("/r/src/a.rs", None, None, (3, 10))));
    }

    #[test]
    fn url_at_reads_the_whole_address() {
        let abre = |filas: &[&str], line: usize, col: u16| {
            let filas: Vec<Vec<Cell>> = filas.iter().map(|f| row(f)).collect();
            let filas: Vec<&[Cell]> = filas.iter().map(Vec::as_slice).collect();
            url_at(&filas, line, col).map(|d| d.url)
        };
        let s = "ver https://x.dev/a_(b)?q=1,2. ya";
        for donde in ["https", "x.dev", "q=1"] {
            let url = abre(&[s], 0, at(s, donde));
            assert_eq!(url.as_deref(), Some("https://x.dev/a_(b)?q=1,2"), "{donde}");
        }
        assert_eq!(abre(&[s], 0, 0), None, "el texto de antes");
        assert_eq!(abre(&[s], 0, at(s, " ya")), None, "el espacio");
        let dos = "http://a.dev y https://b.dev";
        assert_eq!(
            abre(&[dos], 0, at(dos, "b.dev")).as_deref(),
            Some("https://b.dev")
        );
        // Partida en tres renglones: el clic en cualquiera da la dirección entera.
        let partida = ["abre https://x.d", "ev/una/ruta/larg", "a/fin ya        "];
        for (line, col) in [(0, 6), (1, 3), (2, 2)] {
            let url = abre(&partida, line, col);
            assert_eq!(
                url.as_deref(),
                Some("https://x.dev/una/ruta/larga/fin"),
                "{line}"
            );
        }
        // Un renglón que no llega al borde no sigue en el de abajo.
        let url = abre(&["https://x.dev   ", "otra cosa"], 0, 2);
        assert_eq!(url.as_deref(), Some("https://x.dev"));
        // Dónde se subraya: un tramo por renglón.
        let filas: Vec<Vec<Cell>> = partida.iter().map(|f| row(f)).collect();
        let filas: Vec<&[Cell]> = filas.iter().map(Vec::as_slice).collect();
        assert_eq!(
            url_at(&filas, 1, 3).map(|d| d.tramos),
            Some(vec![(0, 5, 15), (1, 0, 15), (2, 0, 4)])
        );
        assert_eq!(abre(&["file:///tmp/a.rs"], 0, 9), None);
        assert_eq!(abre(&["https://x.dev"], 3, 0), None);
    }

    #[test]
    fn path_at_ignores_urls_and_blanks() {
        let s = "ver https://x.dev/a ya";
        assert_eq!(find(s, at(s, "x.dev")), None);
        assert_eq!(find(s, at(s, "https")), None);
        let s = "abre file:///tmp/a.rs";
        assert_eq!(find(s, at(s, "tmp")), None);

        let s = "ver src/a.rs ya";
        assert_eq!(find(s, 3), None, "un espacio");
        assert_eq!(
            path_at(&row(s), at(s, "src"), None, Some(Path::new(H))),
            [],
            "relativa sin cwd"
        );
        assert_eq!(
            path_at(&row("~/a.rs"), 2, Some(Path::new(R)), None),
            [],
            "~ sin home"
        );
    }

    #[test]
    fn span_covers_the_path() {
        let s = "ver src/a.rs ya";
        assert_eq!(find(s, at(s, "src")).map(|t| t.span), Some((4, 11)));
    }

    #[test]
    fn path_at_the_edges_of_the_row() {
        let s = "a.rs y b.rs";
        assert_eq!(find(s, 0), Some(target("/r/a.rs", None, None, (0, 3))));
        let last = s.len() as u16 - 1;
        assert_eq!(find(s, last), Some(target("/r/b.rs", None, None, (7, 10))));
        assert_eq!(find(s, last + 1), None, "fuera de la fila");
        assert_eq!(find("", 0), None, "fila vacía");
        assert_eq!(find("     ", 2), None, "fila en blanco");
    }

    #[test]
    fn a_click_on_the_line_suffix_is_the_same_target() {
        let s = "--> src/app.rs:42:7";
        let whole = find(s, at(s, "app"));
        assert!(whole.is_some());
        assert_eq!(find(s, at(s, "42")), whole);
        assert_eq!(find(s, at(s, ":7")), whole);
        assert_eq!(find(s, s.len() as u16 - 1), whole);
    }

    #[test]
    fn trailing_punctuation_is_not_part_of_the_path() {
        for s in [
            "a.rs)", "a.rs.", "a.rs,", "a.rs;", "a.rs:", "(a.rs).", "[a.rs],",
        ] {
            let t = find(s, at(s, "a")).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(t.path, PathBuf::from("/r/a.rs"), "{s}");
            assert_eq!((t.line, t.col), (None, None), "{s}");
        }
        // El punto que la corta no es parte de la ruta: un clic en él no es un clic en ella.
        assert_eq!(find("a.rs.", 4), None);
        // Algo hecho solo de puntos no queda en nada.
        assert_eq!(find("ve a ..", 6), None);
    }

    #[test]
    fn grep_lines_end_the_path_at_the_line() {
        // `grep -n` pega la línea al texto: «fn» no es parte de la ruta.
        let s = "src/a.rs:12:fn main() {";
        assert_eq!(
            find(s, 0),
            Some(target("/r/src/a.rs", Some(12), None, (0, 10)))
        );
        assert_eq!(find(s, at(s, "fn")), None);
        // Lo que sigue a los dos puntos no es un número: no hay línea.
        let s = "a.rs:12x";
        assert_eq!(find(s, 0), Some(target("/r/a.rs", None, None, (0, 3))));
    }

    #[test]
    fn absolute_home_and_dots_resolve_without_the_disk() {
        assert_eq!(
            find("/etc/hosts", 3).map(|t| t.path),
            Some("/etc/hosts".into())
        );
        assert_eq!(find("~", 0).map(|t| t.path), Some("/h".into()));
        assert_eq!(
            find("../b/./c.rs", 3).map(|t| t.path),
            Some("/r/../b/c.rs".into())
        );
        // `~otro/x` es la casa de otro usuario: no se adivina.
        assert_eq!(find("~otro/x", 2), None);
    }

    #[test]
    fn a_windows_drive_is_not_a_path() {
        // `C:\x` o `C:/x` serían la ruta relativa «C» con un sufijo que no es línea: se descartan enteras.
        assert_eq!(find(r"C:\x\a.rs", 0), None);
        assert_eq!(find(r"C:\x\a.rs", 4), None);
        assert_eq!(find("C:/x/a.rs", 4), None);
    }

    #[test]
    fn quotes_hold_spaces_and_apostrophes_do_not_open_them() {
        let s = "can't open 'a b.rs': no";
        assert_eq!(
            all(s, at(s, "b.rs")),
            [
                target("/r/a b.rs", None, None, (12, 17)),
                target("/r/b.rs", None, None, (14, 17)),
            ]
        );
        // El apóstrofo de «can't» no abre comillas: «open» es una palabra sola.
        assert_eq!(
            find(s, at(s, "open")).map(|t| t.path),
            Some("/r/open".into())
        );
        // Un clic en la comilla misma no es la ruta.
        assert_eq!(find(s, at(s, "'a")), None);
        // Dentro de las comillas, el espacio es parte de la ruta.
        let s = "\"a b.rs:3\"";
        // Ahí no hay palabra suelta: solo sale la cita.
        assert_eq!(
            all(s, at(s, " ")),
            [target("/r/a b.rs", Some(3), None, (1, 8))]
        );
        // Unas comillas con solo espacios no son una ruta.
        assert_eq!(all("x \"  \" y", 3), []);
    }

    #[test]
    fn inside_quotes_the_whole_quote_comes_first_then_the_word() {
        // Una frase entre comillas casi nunca es un archivo: la palabra bajo el clic va de segunda.
        let s = "echo \"ver src/a.rs ya\"";
        assert_eq!(
            all(s, at(s, "src")),
            [
                target("/r/ver src/a.rs ya", None, None, (6, 20)),
                target("/r/src/a.rs", None, None, (10, 17)),
            ]
        );
        // Si la palabra es la cita entera, sale una vez.
        let s = "\"a.rs:3\"";
        assert_eq!(all(s, 2), [target("/r/a.rs", Some(3), None, (1, 6))]);
        // Si la palabra no es ruta, solo queda la cita.
        let s = "\"x ~otro/y\"";
        assert_eq!(
            all(s, at(s, "otro")),
            [target("/r/x ~otro/y", None, None, (1, 9))]
        );
        // Lo que `grep -n` pega tras `:12:` no es de la cita ni de la palabra: nada.
        let s = "'a b.rs:12:fn'";
        assert_eq!(all(s, at(s, "fn")), []);
    }

    #[test]
    fn wide_and_combined_cells_keep_their_columns() {
        // «docs/界.md»: 界 en las columnas 5 y 6; un clic en la de relleno también es la ruta.
        let s = "docs/界.md";
        let t = target("/r/docs/界.md", None, None, (0, 9));
        assert_eq!(find(s, 6), Some(t.clone()));
        assert_eq!(find(s, 0), Some(t));
        // Termina en un ancho: la última columna es la de relleno.
        assert_eq!(find("x/界", 0).map(|t| t.span), Some((0, 3)));

        // «é» como e + acento combinado en una sola celda.
        let mut cells = row("caf");
        cells.push(cell("e\u{301}", Width::Narrow));
        cells.extend(row(".md"));
        assert_eq!(
            path_at(&cells, 3, Some(Path::new(R)), None),
            [target("/r/cafe\u{301}.md", None, None, (0, 6))]
        );
    }

    #[test]
    fn spanish_and_cjk_marks_cut_the_path() {
        // Ruling R14: «», 「」 y （） cortan la palabra; ¿? y ¡! no son parte de la ruta.
        for s in [
            "«src/a.rs»",
            "ver «src/a.rs».",
            "¿abriste src/a.rs?",
            "¡mira src/a.rs!",
            "「src/a.rs」",
            "（src/a.rs）",
            "src/a.rs?!",
        ] {
            let t = find(s, at(s, "src")).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(t.path, PathBuf::from("/r/src/a.rs"), "{s}");
        }
        // Con su línea, también.
        let s = "¿en «src/a.rs:12»?";
        let t = find(s, at(s, "src")).expect("la ruta");
        assert_eq!((t.path, t.line), (PathBuf::from("/r/src/a.rs"), Some(12)));
        // El signo que la cierra no es parte de ella.
        let s = "¿src/a.rs?";
        assert_eq!(find(s, at(s, "?")), None);
    }
}
