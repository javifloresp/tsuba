//! El Markdown de la app, con un solo estilo (`.md` del boceto `barra-panel-markdown.html`). Lo lee iced (`leer`),
//! después de acomodarle lo que no entiende (`preparar`), y aquí se dibuja bloque por bloque (`ver`).

use std::ops::Range;

use iced::widget::markdown::{self, Bullet, HeadingLevel, Item, Settings, Uri, Viewer};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{LineHeight, Span, Wrapping};
use iced::widget::{
    Column, column, container, rich_text, row, scrollable as corre, space, stack, text, themer,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, Right, Theme, border, theme,
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use tsuba_plugin::MAX_MD;

use crate::app::Message;
use crate::destino::con_destino;
use crate::font;
use crate::icons::icon;
use crate::idioma::t;
use crate::layers::barra;
use crate::look::{self, DISPLAY_FONT, LEMA_FONT, TEXT_BOLD, TEXT_FONT, UI_FONT, fade};
use crate::plugins::web_url;
use crate::tocable::{self, ENCOGE, Tocable};

/// El texto: su letra y su renglón, en veces la letra (`.md`, 14.5px/1.65).
const LETRA: f32 = 14.5;
const RENGLON: f32 = 1.65;
/// Lo más ancho de una línea, en ceros (`max-width: 68ch`).
const ANCHO_CH: f32 = 68.0;
/// Los títulos: su letra y su renglón. De `h3` en adelante, el de `h3`.
const H1: [f32; 2] = [30.0, 34.5];
const H2: [f32; 2] = [21.0, 26.25];
const H3: [f32; 2] = [14.5, 20.3];
/// La cursiva y el código en línea, en veces la letra de su renglón.
const CURSIVA: f32 = 1.06;
const CODIGO: f32 = 0.87;
/// La caja del código en línea: su margen a los lados, su alto en veces la letra del renglón y sus esquinas.
const CODIGO_X: f32 = 5.0;
const CODIGO_H: f32 = 1.2;
const CODIGO_RADIO: f32 = 4.0;
/// Un bloque de código: su letra y su renglón, sus márgenes y, arriba a la derecha, su lenguaje y «Copiar».
const BLOQUE: [f32; 2] = [12.5, 20.0];
const BLOQUE_PAD: [f32; 2] = [14.0, 16.0];
const LENGUAJE: f32 = 11.0;
const LENGUAJE_MAX: usize = 20;
const COPIAR: f32 = 14.0;
const COPIAR_PAD: f32 = 4.0;
/// Lo que deja esa etiqueta a sus lados y arriba, y entre el lenguaje y «Copiar».
const ETIQUETA_X: f32 = 8.0;
const ETIQUETA_Y: f32 = 7.0;
const ETIQUETA_GAP: f32 = 10.0;
/// Las esquinas de un bloque de código y de una cita, y el margen de la cita.
const RADIO: f32 = 8.0;
const CITA_PAD: [f32; 2] = [12.0, 14.0];
/// Una lista: lo que ocupa su marca, hasta el texto, entre renglones y entre los bloques de uno.
const MARCA: f32 = 18.0;
const MARCA_GAP: f32 = 8.0;
const RENGLONES: f32 = 3.0;
const EN_RENGLON: f32 = 8.0;
/// Una casilla: su lado, su palomita, sus esquinas y hasta el texto.
const CASILLA: f32 = 16.0;
const PALOMITA: f32 = 12.0;
const CASILLA_GAP: f32 = 10.0;
/// Una tabla: su letra y el margen de sus celdas (iced pone la mitad arriba y abajo).
const TABLA: f32 = 13.5;
const CELDA: f32 = 16.0;
/// El grueso de una barra de desplazamiento.
const BARRA: f32 = 3.0;

/// Lo que entiende iced, más los avisos de GitHub.
const OPCIONES: Options = Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
    .union(Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS)
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_GFM);

/// Cuántas citas y listas se dibujan una dentro de otra. Cada una es una llamada más al acomodarlas: con miles, que
/// caben en el cuerpo de un issue, se acaba la pila y la app se cae.
const HONDO: usize = 32;

/// Cuántos tramos de un párrafo llevan fondo, raya o tachado, y hasta qué letra. iced busca dónde va cada uno
/// recorriendo el párrafo desde el principio, en cada cuadro: con miles, que caben en el cuerpo de un issue, la app se
/// traba.
const MARCADOS: usize = 300;
const MARCADOS_HASTA: usize = 20_000;

/// `texto` como lo entiende iced: sin la marca de un aviso de GitHub (`> [!NOTE]`), que se vería como texto; con el
/// código sangrado entre cercas, porque iced lo junta con el párrafo que sigue; y con las URL sueltas y, con `repo`
/// (dueño y nombre), cada `#123`, como enlaces. Lo que va dentro del código no cambia. Termina donde pase de `HONDO`.
pub fn preparar(texto: &str, repo: Option<(&str, &str)>) -> String {
    acomodar(texto, repo).0
}

/// Lo de `preparar`, y si lo cortó por pasar de `HONDO`.
fn acomodar(texto: &str, repo: Option<(&str, &str)>) -> (String, bool) {
    // En orden, y ninguno empieza antes de que acabe el anterior.
    let mut cambios: Vec<(Range<usize>, String)> = Vec::new();
    // En cuántos enlaces, imágenes y bloques de código va metido.
    let mut dentro = 0;
    // En cuántos `<a>` y `<code>`, y hasta dónde llega la última URL suelta.
    let (mut en_html, mut url_fin) = (0_usize, 0);
    // El bloque de código sangrado en curso: lo que dice y cuántos de sus primeros espacios salen de un tabulador a
    // medias.
    let mut sangrado: Option<(String, usize)> = None;
    // La marca del aviso que acaba de empezar.
    let mut aviso: Option<Range<usize>> = None;
    let (mut hondo, mut fin, mut cortado) = (0, texto.len(), false);
    for (evento, rango) in Parser::new_ext(texto, OPCIONES).into_offset_iter() {
        if let Some(marca) = aviso.take() {
            // Un párrafo sube al renglón de la marca: si no lleva su propio `>`, sin ella quedaría fuera de la cita.
            let hasta = match &evento {
                Event::Start(Tag::Paragraph) => rango.start,
                _ => marca.end,
            };
            cambios.push((marca.start..hasta, String::new()));
        }
        match &evento {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) => hondo += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) => hondo -= 1,
            _ => {}
        }
        if hondo > HONDO {
            (fin, cortado) = (rango.start, true);
            break;
        }
        match evento {
            Event::Start(Tag::BlockQuote(Some(_))) => {
                let cita = &texto[rango.clone()];
                if let Some((i, f)) = cita.find("[!").zip(cita.find(']')) {
                    aviso = Some(rango.start + i..rango.start + f + 1);
                }
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => {
                dentro += 1;
                sangrado = Some((String::new(), 0));
            }
            Event::End(TagEnd::CodeBlock) => {
                dentro -= 1;
                if let Some((codigo, sobran)) = sangrado.take() {
                    cambios.push(cercar(texto, rango, &codigo, sobran));
                }
            }
            Event::Start(
                Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_) | Tag::MetadataBlock(_),
            ) => dentro += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::MetadataBlock(_)) => dentro -= 1,
            Event::Text(t) => {
                if let Some((codigo, sobran)) = &mut sangrado {
                    if codigo.is_empty() && rango.is_empty() {
                        *sobran = t.len();
                    }
                    codigo.push_str(&t);
                } else if dentro == 0 && en_html == 0 {
                    let mut desde = rango.start.max(url_fin);
                    while desde < rango.end {
                        let url = url(texto, desde..rango.end);
                        let hasta = url.as_ref().map_or(rango.end, |u| u.start);
                        if let Some(repo) = repo {
                            cambios.extend(
                                numeros(texto, desde..hasta)
                                    .into_iter()
                                    .map(|r| enlace(texto, r, repo)),
                            );
                        }
                        desde = hasta;
                        if let Some(url) = url {
                            (desde, url_fin) = (url.end, url.end);
                            let va = texto[url.clone()].replace("&amp;", "&");
                            cambios.push((url, format!("<{va}>")));
                        }
                    }
                }
            }
            Event::InlineHtml(html) => match etiqueta(&html) {
                Some(true) => en_html += 1,
                Some(false) => en_html = en_html.saturating_sub(1),
                None => {}
            },
            // Una etiqueta sin cerrar no pasa de su bloque.
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell) => {
                en_html = 0
            }
            _ => {}
        }
    }
    let mut listo = String::with_capacity(texto.len());
    let mut hasta = 0;
    for (rango, nuevo) in cambios {
        listo.push_str(&texto[hasta..rango.start]);
        listo.push_str(&nuevo);
        hasta = rango.end;
    }
    (listo + &texto[hasta..fin], cortado)
}

/// Si la etiqueta `html` abre (`true`) o cierra un `<a>` o un `<code>`: lo de adentro ya es un enlace o es código.
fn etiqueta(html: &str) -> Option<bool> {
    let html = html.strip_prefix('<')?;
    let (nombre, abre) = match html.strip_prefix('/') {
        Some(nombre) => (nombre, false),
        None => (html, true),
    };
    let nombre = nombre.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
    ["a", "code"]
        .iter()
        .any(|n| n.eq_ignore_ascii_case(nombre))
        .then_some(abre)
}

/// El cambio que hace del `#123` que va en `rango` un enlace a su issue.
fn enlace(
    texto: &str,
    rango: Range<usize>,
    (dueno, nombre): (&str, &str),
) -> (Range<usize>, String) {
    let n = &texto[rango.start + 1..rango.end];
    // Pegado a un «!» sería una imagen: lo separa un comentario vacío, que no se ve.
    let aparte = if texto[..rango.start].ends_with('!') {
        "<!-- -->"
    } else {
        ""
    };
    let enlace = format!("{aparte}[#{n}](https://github.com/{dueno}/{nombre}/issues/{n})");
    (rango, enlace)
}

/// Dónde va la primera URL suelta de `texto[rango]`, que puede acabar después: hasta un espacio o algo que no es de
/// una URL, también escrito como entidad (`&lt;`), sin la puntuación de la frase ni un paréntesis o corchete que no se
/// abrió en ella, como en GitHub.
pub(crate) fn url(texto: &str, rango: Range<usize>) -> Option<Range<usize>> {
    texto[rango.clone()]
        .match_indices("://")
        .find_map(|(i, _)| {
            let i = rango.start + i;
            let inicio = ["https", "http"].iter().find_map(|esquema| {
                let inicio = i.checked_sub(esquema.len())?;
                let es = texto.get(inicio..i)?.eq_ignore_ascii_case(esquema);
                (es && inicio >= rango.start).then_some(inicio)
            })?;
            let sitio = &texto[i + 3..];
            if texto[..inicio].ends_with(|c: char| c.is_alphanumeric() || c == '\\')
                || !sitio.starts_with(char::is_alphanumeric)
            {
                return None;
            }
            let fuera = |c: char| c.is_whitespace() || c.is_control() || "<>|`\\".contains(c);
            let mut url = &sitio[..sitio.find(fuera).unwrap_or(sitio.len())];
            for entidad in ["&lt;", "&gt;", "&quot;"] {
                url = url.split(entidad).next().unwrap_or_default();
            }
            let sobran = |abre, cierra| {
                let cuantos = |c: char| url.matches(c).count();
                cuantos(cierra).saturating_sub(cuantos(abre))
            };
            let (mut parentesis, mut corchetes) = (sobran('(', ')'), sobran('[', ']'));
            while let Some(c) = url.chars().next_back() {
                if let Some(antes) = url.strip_suffix("&amp;") {
                    url = antes;
                    continue;
                }
                match c {
                    ')' if parentesis > 0 => parentesis -= 1,
                    ']' if corchetes > 0 => corchetes -= 1,
                    _ if "?!.,:;*_~'\"…»”’".contains(c) => {}
                    _ => break,
                }
                url = &url[..url.len() - c.len_utf8()];
            }
            Some(inicio..i + 3 + url.len())
        })
}

/// El cambio que pone entre cercas el código sangrado `codigo`, que va en `rango` de `texto`. `sobran` son los espacios
/// con los que empieza y que en `texto` son parte de un tabulador.
///
/// Se escribe otra vez el bloque entero: un tabulador puede ser mitad margen de una lista y mitad sangría, y no hay un
/// byte donde partirlo.
fn cercar(texto: &str, rango: Range<usize>, codigo: &str, sobran: usize) -> (Range<usize>, String) {
    let renglon = texto[..rango.start]
        .rfind(['\n', '\r'])
        .map_or(0, |i| i + 1);
    let antes = &texto[renglon..rango.start];
    let marcas = antes.trim_end_matches([' ', '\t']);
    let columna = |s: &str| -> usize {
        s.chars()
            .fold(0, |x, c| if c == '\t' { x / 4 * 4 + 4 } else { x + 1 })
    };
    // Lo que va antes de una casilla (`[ ]`), si la hay: ella no es margen del renglón siguiente.
    let lista = marcas
        .strip_suffix(']')
        .and_then(|m| m.rfind('['))
        .map(|i| &marcas[..i]);
    // Entre las marcas (`>`, `-`, `1.`) y el código, sin los cuatro espacios que lo hacen código. Tras una casilla son
    // parte de `codigo`, y pegada a ella la cerca sería texto.
    let hueco = match lista {
        Some(_) => 1,
        None => (columna(antes) - columna(marcas)).saturating_sub(sobran + 4),
    };
    let hueco = " ".repeat(hueco);
    // Los demás renglones repiten las `>`, y lo que ocupe una lista va en blanco.
    let mut margen = String::new();
    for (i, c) in lista.unwrap_or(marcas).char_indices() {
        if c == '>' {
            margen.push('>');
        } else {
            let ocupa = columna(&marcas[..i + c.len_utf8()]) - columna(&marcas[..i]);
            margen += &" ".repeat(ocupa);
        }
        // Una `>` se queda con el espacio que le siga: si su marca iba pegada (`>- `), le toca uno más.
        if c == '>' && marcas[i + 1..].starts_with(|c| !" \t>".contains(c)) {
            margen.push(' ');
        }
    }
    margen += &hueco;
    let racha = codigo
        .split(|c| c != '~')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let cerca = "~".repeat(racha.max(2) + 1);
    let mut bloque = format!("{marcas}{hueco}{cerca}");
    for linea in codigo.lines() {
        bloque.push('\n');
        bloque += if linea.is_empty() {
            margen.trim_end()
        } else {
            &margen
        };
        bloque += linea;
    }
    bloque += &format!("\n{margen}{cerca}\n");
    (renglon..rango.end, bloque)
}

/// Los `#123` de `texto[rango]` que nombran un issue: no los pegados a una palabra (`a#1`, `dueño/repo#1`, `#1a`), a
/// una dirección (`/#1`) ni a un escape (`\#1`, `&#39;`).
fn numeros(texto: &str, rango: Range<usize>) -> Vec<Range<usize>> {
    let mut hay = Vec::new();
    for (i, _) in texto[rango.clone()].match_indices('#') {
        let i = rango.start + i;
        let cifras = texto[i + 1..rango.end]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        let fin = i + 1 + cifras;
        let pegado = |c: char| c.is_alphanumeric() || "/&\\#=?".contains(c);
        let antes = texto[..i].chars().next_back().is_some_and(pegado);
        let despues = texto[fin..].starts_with(|c: char| c.is_alphanumeric());
        if cifras > 0 && !antes && !despues {
            hay.push(i..fin);
        }
    }
    hay
}

/// Los bloques del cuerpo `texto` de un issue o de un PR, el `numero` («#304») de `repo` («dueño/nombre»). Viene de un
/// plugin: se corta en `MAX_MD`, y un `repo` o un `numero` con otra forma no hacen enlaces. Si no se ve entero, por eso o
/// por pasar de `HONDO`, termina con «Sigue en GitHub.», en `lang`.
pub fn cuerpo(texto: &str, repo: Option<&str>, numero: Option<&str>, lang: &str) -> Vec<Item> {
    let parte = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let repo = repo
        .and_then(|r| r.split_once('/'))
        .filter(|(dueno, nombre)| parte(dueno) && parte(nombre));
    let cabe = &texto[..texto.floor_char_boundary(MAX_MD)];
    let (listo, cortado) = acomodar(cabe, repo);
    let mut items = leer(&listo);
    if cortado || cabe.len() < texto.len() {
        let n = numero
            .and_then(|n| n.strip_prefix('#'))
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let sigue = t(lang, "sigue-en-github");
        // Aparte, y no al final de `listo`: ahí podría caer dentro de una cerca de código que quedó abierta.
        items.extend(leer(&match repo.zip(n) {
            Some(((dueno, nombre), n)) => {
                format!("[{sigue}](https://github.com/{dueno}/{nombre}/issues/{n})")
            }
            None => sigue.to_owned(),
        }));
    }
    items
}

/// Los bloques de `texto`, ya pasado por `preparar`. Se guardan: la vista los pide prestados en cada cuadro.
pub fn leer(texto: &str) -> Vec<Item> {
    markdown::parse(texto).collect()
}

/// `items` en `ancho` px, con el código en `font` (la letra de la rejilla) y todo fundido con `alpha`. Va sobre
/// `look::alzado` (la vista previa) o `look::capa` (la de GitHub). Con `reducir`, «Copiar» cambia de golpe. Solo en una
/// hoja abierta (`open`) responden «Copiar» y los enlaces: la que se va no se queda con los clics.
pub fn ver<'a>(
    items: &'a [Item],
    ancho: f32,
    font: Font,
    alpha: f32,
    reducir: bool,
    open: bool,
) -> Element<'a, Message> {
    let look = Look {
        font,
        alpha,
        reducir,
        open,
        hueco: CODIGO_X / font::ancho("\u{a0}", font, 1.0),
        ancho,
        celda: false,
        cita: false,
    };
    let tope = ANCHO_CH * font::ancho("0", TEXT_FONT, LETRA);
    look.bloques(
        Settings::with_text_size(LETRA, estilo()),
        items,
        false,
        tope,
    )
}

/// El estilo con el que iced arma los tramos. Siempre el mismo, para que los guarde: su letra y su color se los pone
/// `Look::tramos`.
fn estilo() -> markdown::Style {
    markdown::Style {
        font: TEXT_FONT,
        ..markdown::Style::from(theme::Palette::DARK)
    }
}

/// Cómo se dibuja: la letra del código y el tamaño al que su espacio mide `CODIGO_X`, el fundido, el ancho que
/// hay y si va en una celda de una tabla o en una cita.
#[derive(Clone, Copy)]
struct Look {
    font: Font,
    hueco: f32,
    alpha: f32,
    reducir: bool,
    open: bool,
    ancho: f32,
    celda: bool,
    cita: bool,
}

/// La letra de un texto: la normal, la de sus negritas, su tamaño, su renglón y su color.
struct Letra {
    normal: Font,
    negrita: Font,
    medida: [f32; 2],
    color: Color,
}

impl Look {
    fn titulo(&self, nivel: HeadingLevel) -> Letra {
        let (medida, letra) = match nivel {
            HeadingLevel::H1 => (H1, DISPLAY_FONT),
            HeadingLevel::H2 => (H2, DISPLAY_FONT),
            _ => (H3, TEXT_BOLD),
        };
        Letra {
            normal: letra,
            negrita: letra,
            medida,
            color: fade(look::tinta(), self.alpha),
        }
    }

    /// La letra de un párrafo a `px`: la del texto, o la de una celda.
    fn parrafo(&self, px: f32) -> Letra {
        Letra {
            normal: TEXT_FONT,
            negrita: TEXT_BOLD,
            medida: [px, px * RENGLON],
            color: fade(look::suave(), self.alpha),
        }
    }

    /// El color de una viñeta, de un número, de un lenguaje y de «Copiar».
    fn apagado(&self) -> Color {
        fade(look::apagado(), self.alpha)
    }

    /// Los bloques uno debajo del otro, con los huecos del boceto o, en un renglón de una lista (`en_lista`), los
    /// suyos. Solo el código y las tablas pasan de `tope`.
    fn bloques<'a>(
        &self,
        ajustes: Settings,
        items: &'a [Item],
        en_lista: bool,
        tope: f32,
    ) -> Element<'a, Message> {
        let mut columna = Column::new();
        let mut antes = 0.0;
        for (i, item) in items.iter().enumerate() {
            let (arriba, abajo) = match item {
                Item::List { .. } if en_lista => (RENGLONES, EN_RENGLON),
                _ if en_lista => (EN_RENGLON, RENGLONES),
                Item::Heading(HeadingLevel::H1, _) => (26.0, 14.0),
                Item::Heading(HeadingLevel::H2, _) => (26.0, 8.0),
                Item::Heading(..) => (22.0, 6.0),
                Item::Rule => (22.0, 22.0),
                _ => (0.0, 14.0),
            };
            let hueco = if i == 0 { 0.0 } else { arriba.max(antes) };
            antes = abajo;
            let tope = match item {
                Item::CodeBlock { .. } | Item::Table { .. } => f32::INFINITY,
                _ => tope,
            };
            columna = columna.push(
                container(markdown::item(self, ajustes, item, i))
                    .padding(Padding::default().top(hueco))
                    .max_width(tope),
            );
        }
        columna.into()
    }

    /// Los tramos de `texto` con su letra y su color. iced pide la negrita de peso 700 y la cursiva de la misma
    /// familia, y Space Grotesk no tiene ninguna de las dos: se verían en la de respaldo. Pasados `MARCADOS`, los
    /// demás van sin fondo, raya ni tachado; los enlaces se siguen abriendo.
    fn tramos(&self, texto: &markdown::Text, l: &Letra) -> Vec<Span<'static, Uri>> {
        let [px, renglon] = l.medida;
        let tinta = fade(look::tinta(), self.alpha);
        // Lo que le falta a la caja del código y a la raya de un enlace para medir menos que el renglón.
        let caja = (px * CODIGO_H - renglon) / 2.0;
        let raya = px + (renglon - px) / 2.0 - px * 0.08;
        let mut tramos = Vec::new();
        let (mut marcados, mut letras) = (0, 0);
        for tramo in texto.spans(estilo()).iter() {
            let font = tramo.font.unwrap_or(l.normal);
            let mut t = tramo
                .clone()
                .line_height(LineHeight::Absolute(renglon.into()));
            t.color = Some(tinta);
            // Un enlace que no se abre se ve como texto: sin raya y sin la mano del puntero.
            t.link = t.link.filter(|url| web_url(url));
            let codigo = t.highlight.is_some();
            let cabe = marcados < MARCADOS && letras < MARCADOS_HASTA;
            marcados += usize::from(codigo || t.link.is_some() || t.strikethrough);
            letras += t.text.len();
            t.strikethrough &= cabe;
            if codigo && !cabe {
                t.highlight = None;
                tramos.push(t.font(self.font).size(px * CODIGO));
                continue;
            }
            if codigo {
                // iced no aparta el margen de la caja: lo aparta un espacio de ese ancho a cada lado.
                let hueco = Span::new("\u{a0}")
                    .font(self.font)
                    .size(self.hueco)
                    .line_height(LineHeight::Absolute(renglon.into()));
                t.underline = t.link.is_some();
                t = t
                    .font(self.font)
                    .size(px * CODIGO)
                    .background(fade(look::realce(), self.alpha))
                    .border(border::rounded(CODIGO_RADIO))
                    .padding([caja, CODIGO_X]);
                tramos.extend([hueco.clone(), t, hueco]);
                continue;
            }
            t = match (font.style, font.weight) {
                (iced::font::Style::Italic, _) => t.font(LEMA_FONT).size(px * CURSIVA),
                (_, iced::font::Weight::Bold) => t.font(l.negrita),
                _ => {
                    if t.link.is_none() {
                        t.color = Some(l.color);
                    }
                    t.font(l.normal)
                }
            };
            if t.link.is_some() && cabe {
                // La raya fina, de 1 px y en tinta al `SUBRAYA` (D6), va como el fondo del tramo, a la altura del
                // subrayado que iced dibuja bajo el puntero en el color de la letra: ese la tapa y la llena de golpe.
                t = t
                    .background(fade(look::tinta(), tocable::SUBRAYA * self.alpha))
                    .padding(Padding {
                        top: -raya,
                        bottom: raya + 1.0 - renglon,
                        ..Padding::ZERO
                    });
            }
            tramos.push(t);
        }
        tramos
    }

    /// El tema con el que iced pinta una tabla, que solo deja cambiar sus colores (C12): sus rayas, las suaves de la
    /// app, y la barra de una que no cabe.
    fn tema(&self) -> Theme {
        let color = |c| fade(c, self.alpha);
        let (suave, barra) = (color(look::linea_suave()), color(look::linea_fuerte()));
        Theme::custom_with_fn("Tsuba", theme::Palette::DARK, move |paleta| {
            let mut e = theme::palette::Extended::generate(paleta);
            e.background.strong.color = suave;
            e.background.weak.color = Color::TRANSPARENT;
            e.background.strongest.color = barra;
            e.primary.strong.color = barra;
            e
        })
    }

    fn texto<'a>(&self, texto: &markdown::Text, l: &Letra) -> Element<'a, Message> {
        let [px, renglon] = l.medida;
        let tramos = self.tramos(texto, l);
        let enlaza = tramos.iter().any(|t| t.link.is_some());
        let parrafo = rich_text(tramos)
            .size(px)
            .line_height(LineHeight::Absolute(renglon.into()))
            .font(l.normal)
            .color(l.color)
            .wrapping(Wrapping::WordOrGlyph);
        // En la hoja que se va, un enlace no se abre ni pone la mano.
        let parrafo = if self.open {
            parrafo.on_link_click(Message::Enlace)
        } else {
            parrafo
        };
        if enlaza {
            con_destino(parrafo)
        } else {
            parrafo.into()
        }
    }

    /// Un renglón de una lista: su marca, pegada al texto, y sus bloques.
    fn renglon<'a>(
        &self,
        ajustes: Settings,
        marca: impl Into<Element<'a, Message>>,
        ancho: f32,
        hueco: f32,
        bullet: &'a Bullet,
    ) -> Element<'a, Message> {
        let (Bullet::Point { items } | Bullet::Task { items, .. }) = bullet;
        let dentro = Look {
            ancho: (self.ancho - ancho - hueco).max(0.0),
            ..*self
        };
        let marca = container(marca)
            .width(ancho)
            .height(LETRA * RENGLON)
            .align_x(Right)
            .align_y(Center);
        row![marca, dentro.bloques(ajustes, items, true, f32::INFINITY)]
            .spacing(hueco)
            .into()
    }

    /// Una casilla (`.caja`): la marcada, en verde con su palomita.
    fn casilla<'a>(&self, hecha: bool) -> Element<'a, Message> {
        let (fondo, borde) = if hecha {
            (
                Some(Background::Color(fade(look::verde(), self.alpha))),
                look::verde(),
            )
        } else {
            (None, look::apagado())
        };
        let borde = Border {
            color: fade(borde, self.alpha),
            width: 1.0,
            radius: CODIGO_RADIO.into(),
        };
        let adentro: Element<'a, Message> = if hecha {
            icon("check", PALOMITA, fade(look::negro(), self.alpha))
        } else {
            space().into()
        };
        container(adentro)
            .center(CASILLA)
            .style(move |_| container::Style {
                background: fondo,
                border: borde,
                ..container::Style::default()
            })
            .into()
    }

    /// `adentro` a todo lo ancho sobre `color`, con esquinas redondas.
    fn recuadro<'a>(
        &self,
        adentro: impl Into<Element<'a, Message>>,
        color: Color,
    ) -> container::Container<'a, Message> {
        let color = fade(color, self.alpha);
        container(adentro).width(Fill).style(move |_| {
            container::Style::default()
                .background(color)
                .border(border::rounded(RADIO))
        })
    }
}

impl<'a> Viewer<'a, Message> for Look {
    fn on_link_click(url: Uri) -> Message {
        Message::Enlace(url)
    }

    fn heading(
        &self,
        _: Settings,
        nivel: &'a HeadingLevel,
        texto: &'a markdown::Text,
        _: usize,
    ) -> Element<'a, Message> {
        self.texto(texto, &self.titulo(*nivel))
    }

    fn paragraph(&self, ajustes: Settings, texto: &markdown::Text) -> Element<'a, Message> {
        let texto = self.texto(texto, &self.parrafo(ajustes.text_size.0));
        if !self.celda {
            return texto;
        }
        // iced no parte las celdas: sin tope, una frase larga haría la tabla de un solo renglón larguísimo.
        container(texto).max_width(self.ancho * 2.0 / 3.0).into()
    }

    /// Las imágenes no se bajan: sale su texto alternativo.
    fn image(
        &self,
        ajustes: Settings,
        _: &'a Uri,
        _: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, Message> {
        self.paragraph(ajustes, alt)
    }

    /// El código en un solo color, en un bloque del fondo del tema (`look::negro`). Un renglón largo se desplaza a lo
    /// ancho. El primero pasa por debajo del lenguaje y de «Copiar», y deja su ancho al final: al tope, se lee entero.
    fn code_block(
        &self,
        _: Settings,
        lenguaje: Option<&'a str>,
        codigo: &'a str,
        _: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let alpha = self.alpha;
        let fondo = look::negro();
        let codigo = codigo.strip_suffix('\n').unwrap_or(codigo);
        // «json», de «json title="x"» o de «rust,ignore».
        let lenguaje: String = lenguaje
            .and_then(|l| l.split([',', ' ']).next())
            .map(|l| l.chars().take(LENGUAJE_MAX).collect())
            .unwrap_or_default();
        let etiqueta = 2.0 * ETIQUETA_X
            + font::ancho(&lenguaje, UI_FONT, LENGUAJE)
            + ETIQUETA_GAP
            + COPIAR
            + 2.0 * COPIAR_PAD;
        let letras = |codigo: &'a str| {
            text(codigo)
                .font(self.font)
                .size(BLOQUE[0])
                .line_height(LineHeight::Absolute(BLOQUE[1].into()))
                .wrapping(Wrapping::None)
                .color(fade(look::tinta(), alpha))
        };
        let (primero, resto) = match codigo.split_once('\n') {
            Some((primero, resto)) => (primero, Some(letras(resto))),
            None => (codigo, None),
        };
        let aparte = Padding::default().right(etiqueta - BLOQUE_PAD[1]);
        let letras = column![container(letras(primero)).padding(aparte)].push(resto);
        let letras = corre(container(letras).padding(BLOQUE_PAD))
            .direction(Direction::Horizontal(
                Scrollbar::new().width(BARRA).scroller_width(BARRA),
            ))
            .width(Fill)
            .style(move |_, _| barra(alpha));
        let lenguaje = text(lenguaje)
            .font(UI_FONT)
            .size(LENGUAJE)
            .line_height(1.3)
            .wrapping(Wrapping::None)
            .color(self.apagado());
        // Un renglón (`.renglon`): el fondo de tinta al 6 % encima y al 16 % presionado, con tiempo. El ícono trae su
        // color y se queda en el del lenguaje.
        let copiar = Element::new(
            Tocable::new(
                container(icon("copy", COPIAR, self.apagado())).padding(COPIAR_PAD),
                tocable::renglon(look::apagado(), look::tinta()).encoge(ENCOGE),
            )
            .radio(CODIGO_RADIO)
            .alfa(alpha)
            .reducir(self.reducir)
            .on_press(Some(Message::Copiar(codigo.to_owned())))
            .inerte(!self.open),
        );
        let arriba = container(row![lenguaje, copiar].spacing(ETIQUETA_GAP).align_y(Center))
            .padding(Padding::default().left(ETIQUETA_X))
            .style(move |_| container::Style::default().background(fade(fondo, alpha)));
        let arriba = container(arriba)
            .width(Fill)
            .align_x(Right)
            .padding(Padding::default().top(ETIQUETA_Y).right(ETIQUETA_X));
        self.recuadro(stack![letras, arriba], fondo).into()
    }

    fn unordered_list(&self, ajustes: Settings, bullets: &'a [Bullet]) -> Element<'a, Message> {
        let punto = || text("•").font(TEXT_FONT).size(LETRA).color(self.apagado());
        column(bullets.iter().map(|b| match b {
            Bullet::Point { .. } => self.renglon(ajustes, punto(), MARCA, MARCA_GAP, b),
            Bullet::Task { done, .. } => {
                self.renglon(ajustes, self.casilla(*done), CASILLA, CASILLA_GAP, b)
            }
        }))
        .spacing(RENGLONES)
        .into()
    }

    fn ordered_list(
        &self,
        ajustes: Settings,
        desde: u64,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message> {
        let numero = |i: usize| format!("{}.", desde.saturating_add(i as u64));
        let ancho = MARCA.max(font::ancho(&numero(bullets.len()), TEXT_FONT, LETRA).ceil());
        column(bullets.iter().enumerate().map(|(i, b)| {
            let n = text(numero(i))
                .font(TEXT_FONT)
                .size(LETRA)
                .wrapping(Wrapping::None)
                .color(self.apagado());
            self.renglon(ajustes, n, ancho, MARCA_GAP, b)
        }))
        .spacing(RENGLONES)
        .into()
    }

    /// Una cita dentro de otra no suma su fondo, solo su margen: con cada uno, el texto se leería menos.
    fn quote(&self, ajustes: Settings, items: &'a [Item]) -> Element<'a, Message> {
        let dentro = Look {
            ancho: (self.ancho - 2.0 * CITA_PAD[1]).max(0.0),
            cita: true,
            ..*self
        };
        let adentro = dentro.bloques(ajustes, items, false, f32::INFINITY);
        let fondo = if self.cita {
            Color::TRANSPARENT
        } else {
            look::realce()
        };
        self.recuadro(adentro, fondo).padding(CITA_PAD).into()
    }

    fn rule(&self, _: Settings) -> Element<'a, Message> {
        let color = fade(look::linea_suave(), self.alpha);
        container(space())
            .width(Fill)
            .height(1)
            .style(move |_| container::Style::default().background(color))
            .into()
    }

    /// La tabla de iced, con los colores de la app: ella sola pone sus rayas y, si no cabe, su barra.
    fn table(
        &self,
        ajustes: Settings,
        columnas: &'a [markdown::Column],
        filas: &'a [markdown::Row],
    ) -> Element<'a, Message> {
        let celdas = Look {
            celda: true,
            ..*self
        };
        let ajustes = Settings {
            text_size: TABLA.into(),
            spacing: CELDA.into(),
            ..ajustes
        };
        themer(
            Some(self.tema()),
            markdown::table(&celdas, ajustes, columnas, filas),
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Instant;

    use cosmic_text::{Buffer, FontSystem, Metrics, Shaping, fontdb};
    use iced::advanced::Layout as Placed;
    use iced::advanced::graphics::text::to_attributes;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Shell, clipboard};
    use iced::{Point, Rectangle, Size, mouse, window};
    use proptest::prelude::*;

    use super::*;
    use crate::app::tests::app;
    use crate::header::tests::{headless, is, px, render, render_en};
    use crate::look::tests::poner;
    use crate::look::{
        FRAUNCES, FRAUNCES_ITALIC, SPACE_GROTESK, SPACE_GROTESK_BOLD, SPACE_MONO, sobre,
    };
    use crate::tema::contraste;
    use crate::tema::tests::los_14;
    use crate::tocable::tests::{Viva, mano};
    use crate::tocable::{FONDO_ENCIMA, FONDO_PRESION, SUBRAYA};

    const REPO: Option<(&str, &str)> = Some(("estudio-ana", "kiosko-api"));
    /// El ancho de adentro de la vista previa.
    const DENTRO: f32 = 542.0;

    fn fuentes() {
        crate::palette::tests::space_mono();
        crate::palette::tests::space_grotesk();
        crate::palette::tests::fraunces();
    }

    /// Lo que dice `texto` ya leído, tramo por tramo, sin separar los bloques.
    fn dicho(texto: &str) -> String {
        dicho_con(texto, None)
    }

    fn dicho_con(texto: &str, repo: Option<(&str, &str)>) -> String {
        fn junta(items: &[Item], dicho: &mut String) {
            for item in items {
                match item {
                    Item::Heading(_, t) | Item::Paragraph(t) | Item::Image { alt: t, .. } => {
                        for tramo in t.spans(estilo()).iter() {
                            dicho.push_str(&tramo.text);
                        }
                    }
                    Item::CodeBlock { code, .. } => *dicho += &format!("<{code}>"),
                    Item::Quote(items) => {
                        *dicho += "“";
                        junta(items, dicho);
                        *dicho += "”";
                    }
                    Item::List { bullets, .. } => {
                        for Bullet::Point { items } | Bullet::Task { items, .. } in bullets {
                            *dicho += "·";
                            junta(items, dicho);
                        }
                    }
                    Item::Rule | Item::Table { .. } => *dicho += "|",
                }
            }
        }
        let mut dicho = String::new();
        junta(&leer(&preparar(texto, repo)), &mut dicho);
        dicho
    }

    fn look() -> Look {
        Look {
            font: UI_FONT,
            hueco: 8.0,
            alpha: 1.0,
            reducir: false,
            open: true,
            ancho: DENTRO,
            celda: false,
            cita: false,
        }
    }

    /// Los tramos del primer bloque de `texto`, con la letra que les toca.
    fn tramos(texto: &str) -> Vec<Span<'static, Uri>> {
        let items = leer(&preparar(texto, REPO));
        let (texto, letra) = match &items[0] {
            Item::Heading(nivel, t) => (t, look().titulo(*nivel)),
            Item::Paragraph(t) => (t, look().parrafo(LETRA)),
            otro => panic!("{otro:?}"),
        };
        look().tramos(texto, &letra)
    }

    /// Lo que se ve de `texto` en `DENTRO` × `alto` px, sobre `look::alzado`, como en la vista previa.
    fn pinta(texto: &str, alto: f32) -> Vec<u8> {
        pinta_en(texto, DENTRO, alto)
    }

    fn pinta_en(texto: &str, ancho: f32, alto: f32) -> Vec<u8> {
        fuentes();
        let items = leer(&preparar(texto, REPO));
        let hoja = container(ver(&items, ancho, UI_FONT, 1.0, false, true))
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style::default().background(look::alzado()));
        render(hoja.into(), Size::new(ancho, alto))
    }

    /// Los colores de `[x, x + w) × [y, y + h)` de una imagen de `DENTRO` px de ancho.
    fn colores(p: &[u8], (x, y, w, h): (f32, f32, f32, f32)) -> Vec<Color> {
        (0..h as u32)
            .flat_map(|dy| (0..w as u32).map(move |dx| (dx as f32, dy as f32)))
            .map(|(dx, dy)| {
                let [r, g, b] = px(p, DENTRO, x + dx, y + dy);
                Color::from_rgb8(r, g, b)
            })
            .collect()
    }

    /// Las filas de px, de las primeras 60 de una imagen de `DENTRO` px de ancho, con más de 30 px de `c`: las de una
    /// raya.
    fn filas(p: &[u8], c: Color) -> Vec<u32> {
        (0..60)
            .filter(|&y| cuantos(&colores(p, (0.0, y as f32, DENTRO, 1.0)), c) > 30)
            .collect()
    }

    /// Cuántos de `colores` son `c`, salvo el redondeo.
    fn cuantos(colores: &[Color], c: Color) -> usize {
        let cerca = |p: &&Color| {
            let [r, g, b, _] = p.into_rgba8();
            is([r, g, b], c)
        };
        colores.iter().filter(cerca).count()
    }

    /// El contraste con `fondo` del que más se distingue.
    fn lo_mas(colores: &[Color], fondo: Color) -> f32 {
        colores
            .iter()
            .map(|&c| contraste(c, fondo))
            .fold(1.0, f32::max)
    }

    /// Lo que se ve, en hueso y en timbre, que es claro.
    fn en_dos_temas(prueba: impl Fn(&str)) {
        for nombre in ["hueso", "timbre"] {
            let tema = los_14().into_iter().find(|(n, _)| *n == nombre);
            let _hueso = poner(tema.expect("el tema").1);
            prueba(nombre);
        }
    }

    /// Los mensajes de `eventos` con el puntero en `p`, sobre `texto` en una lista que se desplaza, como la de la
    /// vista previa.
    fn manda(texto: &str, p: Point, eventos: &[mouse::Event]) -> Vec<Message> {
        tras(texto, p, eventos).0
    }

    /// Los mensajes de `manda` y cómo se ve después.
    fn tras(texto: &str, p: Point, eventos: &[mouse::Event]) -> (Vec<Message>, Vec<u8>) {
        fuentes();
        let items = leer(&preparar(texto, REPO));
        let mut vista: Element<'_, Message> = corre(ver(&items, DENTRO, UI_FONT, 1.0, false, true))
            .width(Fill)
            .height(Fill)
            .on_scroll(|v| Message::PreviewScrolled(0, v.absolute_offset().y))
            .into();
        let size = Size::new(DENTRO, 200.0);
        let renderer = headless();
        let mut tree = Tree::new(vista.as_widget());
        let node =
            vista
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        // Antes de un evento siempre hubo un cuadro.
        let cuadro = iced::Event::Window(window::Event::RedrawRequested(Instant::now()));
        let eventos = eventos.iter().copied().map(iced::Event::Mouse);
        let mut mensajes = Vec::new();
        for evento in std::iter::once(cuadro).chain(eventos) {
            if matches!(
                evento,
                iced::Event::Mouse(
                    mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }
                )
            ) {
                mensajes.clear();
            }
            vista.as_widget_mut().update(
                &mut tree,
                &evento,
                Placed::new(&node),
                mouse::Cursor::Available(p),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut mensajes),
                &Rectangle::with_size(size),
            );
        }
        (mensajes, render_en(&mut tree, vista, size))
    }

    const CLIC: [mouse::Event; 2] = [
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ];

    #[test]
    fn hidden_comments_go() {
        let dicho_de = "antes <!-- nota --> y\n\n<!--\nTODO: borrar\n-->\n\ndespués";
        assert_eq!(dicho(dicho_de), "antes  ydespués");
        // Uno sin cerrar esconde lo que sigue, como en GitHub.
        assert_eq!(dicho("antes\n\n<!-- sin cerrar\n\ndespués"), "antes");
    }

    #[test]
    fn alert_marks_go() {
        for marca in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION", "note"] {
            let aviso = format!("> [!{marca}]\n> cuidado con `x`");
            assert_eq!(dicho(&aviso), "“cuidado con x”", "{marca}");
        }
        assert_eq!(dicho("> > [!NOTE]\n> > adentro"), "““adentro””");
        assert_eq!(dicho("> [!NOTE]\n    sin su marca"), "“sin su marca”");
        assert_eq!(dicho("> [!NOTE]"), "“”");
        // Lo que no es una marca se queda.
        assert_eq!(dicho("> [!OTRO]\n> x"), "“[!OTRO] x”");
        assert_eq!(
            dicho("> [!NOTE] en el mismo renglón"),
            "“[!NOTE] en el mismo renglón”"
        );
        assert_eq!(dicho("[!NOTE]\nsin cita"), "[!NOTE] sin cita");
    }

    #[test]
    fn an_issue_number_is_a_link() {
        let liga = |n: u32| format!("[#{n}](https://github.com/estudio-ana/kiosko-api/issues/{n})");
        for (texto, n) in [
            ("#2142", 2142),
            ("(#7)", 7),
            ("_#8_", 8),
            ("ve #9, y", 9),
            ("## De #3", 3),
        ] {
            let numero = format!("#{n}");
            assert_eq!(preparar(texto, REPO), texto.replacen(&numero, &liga(n), 1));
            // Sin repo, como en la vista previa, se queda como texto.
            assert_eq!(preparar(texto, None), texto);
        }
        for texto in [
            "a#1",
            "#abc",
            "&#39;",
            "dueño/repo#1",
            "#12a",
            "\\#4",
            "#",
            "C#",
            "[ya #6 enlace](https://x.dev)",
            "![#6](x.png)",
        ] {
            assert_eq!(preparar(texto, REPO), texto);
        }
        // Detrás de un «!», que haría del enlace una imagen.
        assert_eq!(dicho_con("¡listo!#12 y ya", REPO), "¡listo!#12 y ya");
        assert_eq!(dicho_con("\\!#12", REPO), "!#12");
        assert!(matches!(
            leer(&preparar("listo!#12", REPO)).as_slice(),
            [Item::Paragraph(_)]
        ));
        assert!(
            tramos("listo!#12")
                .iter()
                .any(|t| t.text == "#12" && t.link.is_some())
        );
        let tramo = &tramos("ve #2142")[1];
        assert_eq!(tramo.text, "#2142");
        assert_eq!(
            tramo.link.as_deref(),
            Some("https://github.com/estudio-ana/kiosko-api/issues/2142")
        );
    }

    /// Los enlaces de `texto`, ya leído como en un issue: lo que dicen y adónde van.
    fn enlaces(texto: &str) -> Vec<(String, String)> {
        let listo = preparar(texto, REPO);
        let (mut enlaces, mut en_uno) = (Vec::new(), false);
        for evento in Parser::new_ext(&listo, DE_ICED) {
            match evento {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    enlaces.push((String::new(), dest_url.into_string()));
                    en_uno = true;
                }
                Event::End(TagEnd::Link) => en_uno = false,
                Event::Text(t) | Event::Code(t) if en_uno => {
                    enlaces.last_mut().expect("un enlace").0 += &t;
                }
                _ => {}
            }
        }
        enlaces
    }

    #[test]
    fn a_bare_url_is_a_link() {
        for (texto, url) in [
            ("https://x.dev", "https://x.dev"),
            ("ve http://x.dev/a?b=1&c=2#d, y", "http://x.dev/a?b=1&c=2#d"),
            ("HTTPS://x.dev.", "HTTPS://x.dev"),
            ("¿https://x.dev/a?", "https://x.dev/a"),
            ("«https://x.dev/ñ».", "https://x.dev/ñ"),
            ("(https://x.dev/a)", "https://x.dev/a"),
            ("(en https://x.dev/a_(b)).", "https://x.dev/a_(b)"),
            ("[https://x.dev/a]", "https://x.dev/a"),
            ("**https://x.dev/a**", "https://x.dev/a"),
            ("_https://x.dev/a_b_", "https://x.dev/a_b"),
            ("https://x.dev/_next_/a*b*c", "https://x.dev/_next_/a*b*c"),
            // Lo que el lector parte por el énfasis es parte de la URL, también lo que parece un issue.
            ("https://x.dev/_a_#7 y", "https://x.dev/_a_#7"),
            ("*ve https://x.dev/_a_b*", "https://x.dev/_a_b"),
            ("!https://x.dev/a.png", "https://x.dev/a.png"),
            ("https://x.dev/?a=1&amp;b=2 y", "https://x.dev/?a=1&b=2"),
            ("https://x.dev/?a=1&amp;", "https://x.dev/?a=1"),
            ("&lt;https://x.dev&gt;", "https://x.dev"),
            ("&quot;https://x.dev/a&quot;.", "https://x.dev/a"),
            (
                "&lt;a href=&quot;https://x.dev/a&quot;&gt;",
                "https://x.dev/a",
            ),
            ("# Con https://x.dev/a", "https://x.dev/a"),
            ("- [ ] https://x.dev/#5", "https://x.dev/#5"),
            ("> https://x.dev/a\r\n> y", "https://x.dev/a"),
            ("| a |\n|---|\n|https://x.dev/a|\n", "https://x.dev/a"),
            ("https://x.dev/a<br>y", "https://x.dev/a"),
        ] {
            assert_eq!(enlaces(texto), [(url.into(), url.into())], "{texto}");
            // En la vista previa, igual.
            assert_eq!(preparar(texto, None), preparar(texto, REPO), "{texto}");
        }
        // Dos, y el número que sigue.
        let varios: Vec<String> = enlaces("https://a.dev,https://b.dev https://c.dev #7")
            .into_iter()
            .map(|e| e.0)
            .collect();
        assert_eq!(
            varios,
            ["https://a.dev,https://b.dev", "https://c.dev", "#7"]
        );
        for texto in [
            "`https://x.dev`",
            "```\nhttps://x.dev\n```",
            "<!-- https://x.dev -->",
            "<a href=\"https://x.dev\">x</a>",
            "y <a href=\"https://x.dev\">https://x.dev #7</a>",
            "y <code>https://x.dev #7</code>",
            "<p>\nhttps://x.dev\n</p>",
            "xhttps://x.dev",
            "ftp://x.dev",
            "javascript://x.dev",
            "\\https://x.dev",
            "https://",
            "https://.",
            "https:// x.dev",
        ] {
            assert_eq!(preparar(texto, REPO), texto);
            assert_eq!(enlaces(texto), [], "{texto}");
        }
        for texto in [
            "[ya](https://x.dev)",
            "<https://x.dev>",
            "[https://x.dev](https://x.dev)",
        ] {
            assert_eq!(preparar(texto, REPO), texto);
        }
        // Lo de después de un `<a>` sin cerrar sí, en otro párrafo.
        assert_eq!(enlaces("y <a> https://a.dev\n\nhttps://b.dev").len(), 1);
        // Se abre con un clic.
        let mensajes = manda("https://x.dev/largo", Point::new(20.0, 12.0), &CLIC);
        assert!(
            matches!(mensajes.as_slice(), [Message::Enlace(url)] if url == "https://x.dev/largo"),
            "{mensajes:?}"
        );
    }

    /// Lo que dice el último bloque de `items` y adónde va su enlace.
    fn ultimo(items: &[Item]) -> (String, Option<String>) {
        let Some(Item::Paragraph(texto)) = items.last() else {
            panic!("{:?}", items.last())
        };
        let tramos = texto.spans(estilo());
        let dice = tramos.iter().map(|t| t.text.as_ref()).collect();
        (dice, tramos.iter().find_map(|t| t.link.clone()))
    }

    #[test]
    fn a_cut_body_says_there_is_more() {
        let (repo, numero) = (Some("estudio-ana/kiosko-api"), Some("#2148"));
        let url = "https://github.com/estudio-ana/kiosko-api/issues/2148";
        let enorme = "ñandú ".repeat(20_000);
        let hondo = format!("hola\n\n{}x\n\nadiós", "> ".repeat(40));
        // Cortado dentro de una cerca y de un comentario, que se comerían lo que siga.
        let cerca = format!("```\n{enorme}");
        let comentario = format!("hola\n\n<!-- {enorme}");
        for texto in [&enorme, &hondo, &cerca, &comentario] {
            let items = cuerpo(texto, repo, numero, "es");
            let sigue = ("Sigue en GitHub.".to_owned(), Some(url.to_owned()));
            assert_eq!(ultimo(&items), sigue, "{texto:.20}");
            let items = cuerpo(texto, repo, numero, "en");
            assert_eq!(ultimo(&items).0, "More on GitHub.");
            // Sin saber de cuál es, lo dice y no enlaza.
            for (repo, numero) in [(None, numero), (repo, None), (repo, Some("#1/../x"))] {
                let sigue = ("Sigue en GitHub.".to_owned(), None);
                assert_eq!(ultimo(&cuerpo(texto, repo, numero, "es")), sigue);
            }
        }
        // De lo cortado no se ve más que el tope.
        let items = cuerpo(&cerca, repo, numero, "es");
        assert!(matches!(&items[0], Item::CodeBlock { code, .. } if code.len() <= MAX_MD));
        // Uno que cabe no lo lleva.
        let justo = "x".repeat(MAX_MD);
        for texto in [justo.as_str(), "```\nx", "hola"] {
            assert_eq!(cuerpo(texto, repo, numero, "es").len(), 1);
        }
    }

    #[test]
    fn only_a_real_repo_makes_links() {
        let va = |repo| ultimo(&cuerpo("ve #7", repo, None, "es")).1;
        assert_eq!(
            va(Some("a-b/c_d.e")).as_deref(),
            Some("https://github.com/a-b/c_d.e/issues/7")
        );
        for repo in [
            "a",
            "a/",
            "/b",
            "a/b/c",
            "a b/c",
            "a/b)",
            "a/b?x",
            "á/b",
            "a/../b",
            "https://x/y",
            "",
        ] {
            assert_eq!(va(Some(repo)), None, "{repo}");
        }
        assert_eq!(va(None), None);
    }

    #[test]
    fn code_is_left_alone() {
        for texto in [
            "`#12` y `[!NOTE]`",
            "```\n> [!NOTE]\n#12\n```",
            "~~~sh\n#12\n~~~\n",
            "---\nissue: #12\n---\n\nx",
        ] {
            assert_eq!(preparar(texto, REPO), texto);
        }
    }

    #[test]
    fn indented_code_is_a_block() {
        // iced no lo lee: daba un bloque vacío y juntaba el código con el párrafo que sigue.
        for (texto, queda) in [
            (
                "uno\n\n    a #12\n      b\n\n    c\n\ndos",
                "uno<a #12\n  b\n\nc\n>dos",
            ),
            ("\ta\n\t\tb", "<a\n\tb\n>"),
            ("> x\n>\n>     a\n>     b\n>\n> y", "“x<a\nb\n>y”"),
            ("- x\n\n      a\n\n  y", "·x<a\n>y"),
            ("1.     a\n       b\n", "·<a\nb\n>"),
        ] {
            assert_eq!(dicho(texto), queda, "{texto:?}");
        }
        assert!(!preparar("uno\n\n    #12\n", REPO).contains("github.com"));
    }

    /// Con las que lee iced, que no sabe de avisos.
    const DE_ICED: Options = OPCIONES.difference(Options::ENABLE_GFM);

    /// El código de cada bloque de `texto`, leído con `opciones`, sin el salto final.
    fn codigos(texto: &str, opciones: Options) -> Vec<String> {
        let mut codigos: Vec<String> = Vec::new();
        let mut en_codigo = false;
        for evento in Parser::new_ext(texto, opciones) {
            match evento {
                Event::Start(Tag::CodeBlock(_)) => {
                    codigos.push(String::new());
                    en_codigo = true;
                }
                Event::End(TagEnd::CodeBlock) => en_codigo = false,
                Event::Text(t) if en_codigo => *codigos.last_mut().expect("un bloque") += &t,
                _ => {}
            }
        }
        codigos
            .into_iter()
            .map(|c| c.strip_suffix('\n').unwrap_or(&c).to_owned())
            .collect()
    }

    /// Lo demás que dice `texto`, sin espacios.
    fn prosa(texto: &str, opciones: Options) -> String {
        let mut en_codigo = false;
        let mut prosa = String::new();
        for evento in Parser::new_ext(texto, opciones) {
            match evento {
                Event::Start(Tag::CodeBlock(_)) => en_codigo = true,
                Event::End(TagEnd::CodeBlock) => en_codigo = false,
                Event::Text(t) | Event::Code(t) if !en_codigo => prosa += &t,
                _ => {}
            }
        }
        prosa.retain(|c| !c.is_whitespace());
        prosa
    }

    #[test]
    fn tabs_indent_code_in_a_list() {
        // Con dos tabuladores, el código empieza a medio tabulador: el lector pone los espacios que sobran.
        for (texto, queda) in [
            ("- uno\n\n\t\tcodigo\n\t\tmas\n", "·uno<  codigo\n  mas\n>"),
            ("1. uno\n\n\t\tcodigo\n\t\tmas\n", "·uno< codigo\n mas\n>"),
            ("- uno\n\n  \tcodigo\n\n\t  mas\n\ny", "·unocodigo<mas\n>y"),
            (
                "- uno\n\n \t\tcodigo\n\t  \tmas\n",
                "·uno<  codigo\n\tmas\n>",
            ),
            ("-\t\tcodigo\n\n\t\t\tmas\n", "·<  codigo\n\n  \tmas\n>"),
            (">\t\tcodigo\n>\n> y\n", "“<  codigo\n>y”"),
            (">-     codigo\n>       mas\n", "“·<codigo\nmas\n>”"),
            (">> -\t\tcodigo\n>>\n>> y\n", "““·<   codigo\n>y””"),
            // Si la cerca va más adentro que el texto de la lista, lo que sigue se sale de ella.
            ("- \t\tuno\n  ~~~\n- \n", "·<  uno\n><>·"),
            ("    a\r\n    b\r\n\r\n    c\r\ny", "<a\nb\n\nc\n>y"),
            // Tras una casilla, con cinco espacios o más: la cerca no se pega a ella.
            ("- [ ]     hacer esto\n", "·< hacer esto\n>"),
            ("- [x]      hacer\n- [ ] y\n", "·<  hacer\n>·y"),
            ("> 1. [ ] \t\tuno\n> 2. dos\n", "“·<\tuno\n>·dos”"),
        ] {
            assert_eq!(dicho(texto), queda, "{texto:?}");
        }
    }

    #[test]
    fn tildes_do_not_close_the_code() {
        let texto = "    uno\n    ~~~~~~~~\n    ~~~~~~~~~~~~ dos\n\n# Título\n\ny un párrafo\n";
        assert_eq!(
            dicho(texto),
            "<uno\n~~~~~~~~\n~~~~~~~~~~~~ dos\n>Títuloy un párrafo"
        );
        let items = leer(&preparar(texto, REPO));
        assert!(
            matches!(
                items.as_slice(),
                [
                    Item::CodeBlock { .. },
                    Item::Heading(HeadingLevel::H1, _),
                    Item::Paragraph(_)
                ]
            ),
            "{items:?}"
        );
    }

    proptest! {
        #[test]
        fn preparing_keeps_the_code(
            // Renglones con su marca, su sangría y lo que dicen, con más listas, vacíos y tabuladores de lo normal.
            renglones in prop::collection::vec(
                (
                    prop::sample::select(vec![
                        "", "", "", "- ", "-", "1. ", "> ", ">", "> - ", ">- ", "- > ", ">> ", "- 1. ", "- [ ] ",
                        "- [x]", "> 1. [ ] ",
                    ]),
                    prop::sample::select(vec!["", "", "  ", "    ", "\t", "\t\t", "\t\t", " \t\t", "\t  \t", "   \t"]),
                    prop::sample::select(vec![
                        "", "", "", "uno", "codigo", "codigo", "~~~", "~~~~~~~~~", "```", "a#1 #12", "!#3",
                        "[!NOTE]\n> aviso", "字 `x`", "|-|", "(https://x.dev/a_b_(c)).", "https://x.dev#4`x`",
                    ]),
                    prop::sample::select(vec!["\n", "\n", "\n", "\n\n", "\r\n"]),
                ),
                1..12,
            ),
        ) {
            let texto: String = renglones.iter().flat_map(|(a, b, c, d)| [*a, *b, *c, *d]).collect();
            let listo = preparar(&texto, None);
            prop_assert_eq!(codigos(&listo, DE_ICED), codigos(&texto, OPCIONES), "{:?} → {:?}", &texto, &listo);
            prop_assert_eq!(prosa(&listo, DE_ICED), prosa(&texto, OPCIONES), "{:?} → {:?}", &texto, &listo);
            let repo = preparar(&texto, REPO);
            prop_assert_eq!(codigos(&repo, DE_ICED), codigos(&texto, OPCIONES), "{:?} → {:?}", &texto, &repo);
        }

        #[test]
        fn preparing_never_panics(
            partes in prop::collection::vec(
                prop::sample::select(vec![
                    "- ", "-", "1. ", "> ", ">", "\t", "\t\t", "    ", " ", "\n", "\n\n", "\r", "uno", "~~~~", "```",
                    "#12", "!#3", "[!NOTE]", "[ ] ", "[", "](x)", "`", "|", "|-|\n", "字", "<!--", "---\n", "\\", "&#39;",
                    "https://", "http://x.dev", "://", "<a>", "</a>", "<code>", "(", ")", "**", "_", "é", "<", ">x",
                ]),
                0..40,
            ),
        ) {
            let _ = leer(&preparar(&partes.concat(), REPO));
        }
    }

    thread_local! {
        static ABIERTAS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn only_web_links_open() {
        let mut app = app();
        app.opener = |url| ABIERTAS.with(|a| a.borrow_mut().push(url.to_owned()));
        let otros = [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "docs/plugins.md",
            "../x",
            "#ancla",
            "mailto:a@b.c",
            "/Applications/Calculator.app",
        ];
        for url in otros {
            let _ = app.update(Message::Enlace(url.into()));
            // Ni se ven como enlaces: sin raya, sin clic y del color de su renglón.
            let texto = tramos(&format!("ve [esto]({url}) ya"));
            assert_eq!(texto[1].text, "esto");
            assert_eq!((&texto[1].link, texto[1].highlight), (&None, None), "{url}");
            assert_eq!(texto[1].color, texto[0].color, "{url}");
        }
        assert!(ABIERTAS.with(|a| a.borrow().is_empty()));
        let _ = app.update(Message::Enlace("https://docs.rs/iced".into()));
        assert_eq!(
            ABIERTAS.with(|a| a.borrow().clone()),
            ["https://docs.rs/iced"]
        );

        // El clic en uno de la web lo manda; en uno que no, nada.
        let en = Point::new(20.0, 12.0);
        let mensajes = manda("[un enlace largo](https://x.dev)", en, &CLIC);
        assert!(
            matches!(mensajes.as_slice(), [Message::Enlace(url)] if url == "https://x.dev"),
            "{mensajes:?}"
        );
        assert!(manda("[un enlace largo](docs/x.md)", en, &CLIC).is_empty());
    }

    #[test]
    fn copy_takes_the_block() {
        let texto = "```json title=x\n{\n  \"a\": 1\n}\n```";
        let en = Point::new(DENTRO - 8.0 - 11.0, 7.0 + 11.0);
        let mensajes = manda(texto, en, &CLIC);
        assert!(
            matches!(mensajes.as_slice(), [Message::Copiar(c)] if c == "{\n  \"a\": 1\n}"),
            "{mensajes:?}"
        );
        let hechas = crate::ajustes::tests::acciones(app().update(Message::Copiar("x".into())));
        assert_eq!(hechas.len(), 1);
        assert!(format!("{hechas:?}").contains("Clipboard"), "{hechas:?}");
    }

    #[test]
    fn copy_answers_with_time() {
        fuentes();
        let items = leer("```json\n{}\n```");
        let size = Size::new(DENTRO, 80.0);
        let mut v = Viva::de(ver(&items, DENTRO, UI_FONT, 1.0, false, true), size);
        // «Copiar», y un px de su fondo, en su margen de arriba.
        let copiar = Point::new(DENTRO - 8.0 - 11.0, 7.0 + 11.0);
        let fondo = |v: &mut Viva<'_>, c| {
            let pixeles = v.pixeles(c);
            px(&pixeles, DENTRO, copiar.x, 7.0 + 1.0)
        };
        let (fuera, encima) = (mouse::Cursor::Unavailable, mouse::Cursor::Available(copiar));
        let t0 = Instant::now();
        v.cuadro(t0, fuera);
        let reposo = fondo(&mut v, fuera);
        assert!(is(reposo, look::negro()), "{reposo:?}");
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(mouse::Event::CursorMoved { position: copiar }, encima);
        v.cuadro(t0, encima);
        v.cuadro(t0 + look::MEDIO / 4, encima);
        let seis = sobre(look::tinta(), FONDO_ENCIMA, look::negro());
        let medio = fondo(&mut v, encima);
        assert!(
            !is(medio, seis) && !is(medio, look::negro()),
            "se enciende con tiempo: {medio:?}"
        );
        v.cuadro(t0 + look::MEDIO, encima);
        let lleno = fondo(&mut v, encima);
        assert!(is(lleno, seis), "{lleno:?} contra {seis:?}");
    }

    #[test]
    fn while_its_sheet_leaves_copy_and_links_do_not_answer() {
        fuentes();
        let size = Size::new(DENTRO, 80.0);
        let t0 = Instant::now();
        // Lo que manda un clic en `p` sobre `texto`, en una hoja abierta (`open`) o que se va, y la mano encima.
        let clic = |texto: &str, p: Point, open: bool| {
            let items = leer(&preparar(texto, REPO));
            let mut v = Viva::de(ver(&items, DENTRO, UI_FONT, 1.0, false, open), size);
            let encima = mouse::Cursor::Available(p);
            v.cuadro(t0, encima);
            v.raton(mouse::Event::CursorMoved { position: p }, encima);
            let mano = mano(&v, encima);
            for ev in CLIC {
                v.raton(ev, encima);
            }
            (std::mem::take(&mut v.mensajes), mano)
        };
        let copiar = Point::new(DENTRO - 8.0 - 11.0, 7.0 + 11.0);
        let enlace = Point::new(15.0, 12.0);
        for (que, texto, p) in [
            ("Copiar", "```json\n{}\n```", copiar),
            ("enlace", "[enlace](https://x.dev)", enlace),
        ] {
            // Abierta, responde.
            let (mensajes, mano) = clic(texto, p, true);
            assert_eq!(mensajes.len(), 1, "{que}: {mensajes:?}");
            assert_eq!(mano, mouse::Interaction::Pointer, "{que}");
            // La que se va, no: ni manda nada ni pone la mano.
            let (mensajes, mano) = clic(texto, p, false);
            assert!(mensajes.is_empty(), "{que}: {mensajes:?}");
            assert_eq!(mano, mouse::Interaction::default(), "{que}");
        }
    }

    #[test]
    fn the_wheel_over_code_scrolls_the_sheet() {
        // Un renglón larguísimo se desplaza a lo ancho, y la rueda hacia abajo sigue moviendo la hoja.
        let texto = format!(
            "```\n{}\n```\n\n{}",
            "x".repeat(400),
            "renglón\n\n".repeat(30)
        );
        let rueda = |x, y| {
            [mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x, y },
            }]
        };
        let en = Point::new(100.0, 20.0);
        let mensajes = manda(&texto, en, &rueda(0.0, -40.0));
        assert!(
            matches!(mensajes.as_slice(), [Message::PreviewScrolled(_, y)] if *y == 40.0),
            "{mensajes:?}"
        );
        assert!(manda(&texto, en, &rueda(-40.0, 0.0)).is_empty());
    }

    /// Un sistema de fuentes solo con las incluidas: así se nota cuál contesta.
    fn incluidas() -> FontSystem {
        let mut db = fontdb::Database::new();
        for bytes in [
            SPACE_MONO,
            FRAUNCES,
            FRAUNCES_ITALIC,
            SPACE_GROTESK,
            SPACE_GROTESK_BOLD,
        ] {
            db.load_font_data(bytes.to_vec());
        }
        FontSystem::new_with_locale_and_db("es".into(), db)
    }

    #[test]
    fn each_kind_draws() {
        let mut fonts = incluidas();
        let mut en = |texto: &str, quiero: &[(&str, Font)]| {
            let tramos = tramos(texto);
            let vistos: Vec<(&str, Font)> = tramos
                .iter()
                .filter(|t| t.text != "\u{a0}")
                .map(|t| (t.text.as_ref(), t.font.expect("su letra")))
                .collect();
            assert_eq!(vistos, quiero, "{texto}");
            // Y ninguno cae en la de respaldo (C10): la cara que contesta es la que se pidió.
            for t in &tramos {
                let pedida = to_attributes(t.font.unwrap());
                let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.5, 24.0));
                buffer.set_text(&mut fonts, &t.text, &pedida, Shaping::Advanced, None);
                buffer.shape_until_scroll(&mut fonts, false);
                for g in buffer.layout_runs().flat_map(|r| r.glyphs.iter()) {
                    let cara = fonts.db().face(g.font_id).expect("la cara existe");
                    assert_ne!(g.glyph_id, 0, "«{}»", t.text);
                    assert_eq!(
                        (
                            fontdb::Family::Name(&cara.families[0].0),
                            cara.weight,
                            cara.style
                        ),
                        (pedida.family, pedida.weight, pedida.style),
                        "«{}»",
                        t.text
                    );
                }
            }
        };
        en("# Uno *dos*", &[("Uno ", DISPLAY_FONT), ("dos", LEMA_FONT)]);
        en(
            "## Uno **dos**",
            &[("Uno ", DISPLAY_FONT), ("dos", DISPLAY_FONT)],
        );
        en(
            "### Uno **dos**",
            &[("Uno ", TEXT_BOLD), ("dos", TEXT_BOLD)],
        );
        en(
            "a **b** *c* ***d*** `e` **`f`** [g](https://x.dev)",
            &[
                ("a ", TEXT_FONT),
                ("b", TEXT_BOLD),
                (" ", TEXT_FONT),
                ("c", LEMA_FONT),
                (" ", TEXT_FONT),
                ("d", LEMA_FONT),
                (" ", TEXT_FONT),
                ("e", UI_FONT),
                (" ", TEXT_FONT),
                ("f", UI_FONT),
                (" ", TEXT_FONT),
                ("g", TEXT_FONT),
            ],
        );
    }

    #[test]
    fn a_paragraph_marks_only_its_first_spans() {
        // iced busca dónde va cada tramo con fondo, raya o tachado recorriendo el párrafo, y en cada cuadro.
        let marcados = |tramos: &[Span<'_, Uri>]| {
            let marcado =
                |t: &&Span<'_, Uri>| t.highlight.is_some() || t.underline || t.strikethrough;
            tramos.iter().filter(marcado).count()
        };
        for (parte, dice, enlaza) in [
            ("#1 ", "#1", true),
            ("`a` ", "a", false),
            ("http://x.dev/a ", "http://x.dev/a", true),
            ("~~a~~ ", "a", false),
            ("[`a`](http://x.dev) ", "a", true),
            ("~~#1~~ ", "#1", true),
        ] {
            for antes in ["", "# "] {
                let todos = tramos(&format!("{antes}{}", parte.repeat(1_000)));
                assert_eq!(marcados(&todos), 300, "{antes}{parte}");
                // Los demás se quedan, y los que llevan a algún lado se siguen abriendo.
                let dicen: Vec<_> = todos.iter().filter(|t| t.text == dice).collect();
                assert_eq!(dicen.len(), 1_000, "{antes}{parte}");
                let abren = dicen.iter().filter(|t| t.link.is_some()).count();
                assert_eq!(abren, if enlaza { 1_000 } else { 0 }, "{antes}{parte}");
                // Con su letra, lleven fondo o no.
                assert!(dicen.iter().all(|t| t.font == dicen[0].font), "{parte}");
            }
        }
        // Muy adentro de un párrafo cada uno cuesta más: ahí, ninguno.
        let lejos = tramos(&format!("{}{}", "palabra ".repeat(2_500), "#1 ".repeat(50)));
        assert_eq!(marcados(&lejos), 0);
        assert_eq!(lejos.iter().filter(|t| t.link.is_some()).count(), 50);
        let cerca = tramos(&format!("{}{}", "palabra ".repeat(1_000), "#1 ".repeat(50)));
        assert_eq!(marcados(&cerca), 50);
    }

    /// La línea del código y, arriba a la derecha, el lenguaje.
    const LINEA: (f32, f32, f32, f32) = (16.0, 14.0, 40.0, 20.0);
    const LENG: (f32, f32, f32, f32) = (DENTRO - 8.0 - 22.0 - 10.0 - 28.0, 11.0, 28.0, 16.0);

    #[test]
    fn a_code_block_reads_on_its_ground() {
        en_dos_temas(|nombre| {
            let p = pinta("```json\nMMMMM\n```", 60.0);
            let fondo = look::negro();
            // El bloque va sobre el fondo del tema, de orilla a orilla, y la hoja sigue debajo.
            let dentro = colores(&p, (80.0, 3.0, 300.0, 42.0));
            assert_eq!(cuantos(&dentro, fondo), dentro.len(), "{nombre}");
            assert!(contraste(fondo, look::alzado()) > 1.02, "{nombre}");
            let debajo = colores(&p, (80.0, 50.0, 300.0, 8.0));
            assert_eq!(cuantos(&debajo, look::alzado()), debajo.len(), "{nombre}");
            // Sus letras, en tinta; su lenguaje y «Copiar», en apagado.
            let letras = colores(&p, LINEA);
            assert!(cuantos(&letras, look::tinta()) > 10, "{nombre}");
            assert!(lo_mas(&letras, fondo) >= 4.5, "{nombre}");
            let leng = lo_mas(&colores(&p, LENG), fondo);
            assert!(leng >= 4.5, "{nombre}: {leng}");
            let copiar = lo_mas(&colores(&p, (DENTRO - 30.0, 7.0, 22.0, 22.0)), fondo);
            assert!(copiar >= 3.0, "{nombre}: {copiar}");
            // Sin lenguaje, ahí no hay nada.
            let sin = pinta("```\nMMMMM\n```", 60.0);
            assert_eq!(lo_mas(&colores(&sin, LENG), fondo), 1.0, "{nombre}");
        });
    }

    #[test]
    fn the_end_of_a_long_first_line_is_not_covered() {
        // Al tope, las cuatro «M» del final quedan a la izquierda de la etiqueta. Los puntos no llegan a su altura.
        let altas = |n: usize, lenguaje: &str| {
            let texto = format!("```{lenguaje}\n{}MMMM\n```", ".".repeat(n));
            let rueda = [mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: -9000.0, y: 0.0 },
            }];
            let p = tras(&texto, Point::new(100.0, 20.0), &rueda).1;
            // 8 px a cada lado, 10 entre el lenguaje y el ícono, y 22 del botón; el lenguaje se corta en 20 letras.
            let corto: String = lenguaje.chars().take(20).collect();
            let etiqueta = 2.0 * 8.0 + crate::font::ancho(&corto, UI_FONT, LENGUAJE) + 10.0 + 22.0;
            let cuatro = 4.0 * crate::font::ancho("M", UI_FONT, BLOQUE[0]);
            let aqui = (DENTRO - etiqueta - cuatro, 18.0, cuatro, 8.0);
            lo_mas(&colores(&p, aqui), look::negro())
        };
        for (n, lenguaje) in [
            (200, ""),
            (200, "json"),
            (200, "un-lenguaje-larguisimo-de-mas"),
            (60, "json"),
        ] {
            let visto = altas(n, lenguaje);
            assert!(visto >= 4.5, "{n} {lenguaje}: {visto}");
        }
        // Uno que cabe con su etiqueta no se desplaza: se ve igual después de la rueda.
        let corto = "```json\nMMMM\nMMMMMMMM\n```";
        let rueda = [mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: -9000.0, y: 0.0 },
        }];
        let en = Point::new(100.0, 20.0);
        assert!(tras(corto, en, &[]).1 == tras(corto, en, &rueda).1);
    }

    #[test]
    fn the_boxes_read() {
        en_dos_temas(|nombre| {
            // La marcada es un cuadro verde, con una palomita que se ve sobre él.
            let llena = colores(&pinta("- [x] uno", 30.0), (0.0, 4.0, CASILLA, CASILLA));
            let verdes = cuantos(&llena, look::verde());
            assert!(verdes > 150, "{nombre}: {verdes}");
            let palomita = colores(&pinta("- [x] uno", 30.0), (3.0, 7.0, 10.0, 10.0));
            let palomita = lo_mas(&palomita, look::verde());
            assert!(palomita >= 3.0, "{nombre}: {palomita}");
            // La vacía es de la hoja, con un borde que se ve.
            let p = pinta("- [ ] uno", 30.0);
            let dentro = colores(&p, (3.0, 7.0, 10.0, 10.0));
            assert_eq!(cuantos(&dentro, look::alzado()), 100, "{nombre}");
            let borde = lo_mas(&colores(&p, (0.0, 4.0, CASILLA, CASILLA)), look::alzado());
            assert!(borde >= 3.0, "{nombre}: {borde}");
        });
    }

    #[test]
    fn a_table_shows_its_lines_and_its_bar() {
        en_dos_temas(|nombre| {
            // Como queda en la imagen, de 8 bits por canal.
            let [r, g, b, _] = look::alzado().into_rgba8();
            let hoja = Color::from_rgb8(r, g, b);
            let mezcla = |c: Color| sobre(c, c.a, hoja);
            // Cuánto cambia una columna de px respecto a la hoja: la raya cae entre dos px y se reparte.
            let cambio =
                |colores: &[Color]| colores.iter().map(|c| (c.r - hoja.r).abs()).sum::<f32>();
            let raya = cambio(&colores(
                &pinta("| a | b |\n|---|---|\n| c | d |\n", 100.0),
                (2.0, 0.0, 1.0, 100.0),
            ));
            let suave = cambio(&[mezcla(look::linea_suave())]);
            assert!(suave > 0.05, "{nombre}: {suave}");
            assert!(
                (raya - suave).abs() < 0.02,
                "{nombre}: {raya} contra {suave}"
            );
            // La que no cabe lleva su barra, del color de las demás.
            let ancha = format!(
                "|{0}\n|{1}\n|{0}\n",
                " una celda |".repeat(12),
                "---|".repeat(12)
            );
            let barra = cuantos(
                &colores(&pinta(&ancha, 120.0), (0.0, 60.0, 100.0, 60.0)),
                mezcla(look::linea_fuerte()),
            );
            assert!(barra > 500, "{nombre}: {barra}");
        });
    }

    #[test]
    fn links_rules_and_quotes_show() {
        en_dos_temas(|nombre| {
            let hoja = look::alzado();
            let mezcla = |c: Color| sobre(c, c.a, hoja);
            let todo = (0.0, 0.0, DENTRO, 60.0);
            let hay = |texto: &str, c| cuantos(&colores(&pinta(texto, 60.0), todo), c);
            // El web lleva su raya; el que no se abre, ninguna.
            let fino = sobre(look::tinta(), SUBRAYA, hoja);
            let rayas = |texto: &str| filas(&pinta(texto, 60.0), fino).len();
            assert_eq!(rayas("[enlace](https://x.dev)"), 1, "{nombre}");
            assert_eq!(rayas("[enlace](x.md)"), 0, "{nombre}");
            let raya = hay("---", mezcla(look::linea_suave()));
            assert!(raya as f32 > DENTRO - 4.0, "{nombre}: {raya}");
            assert!(hay("> x", mezcla(look::realce())) > 10_000, "{nombre}");
        });
    }

    #[test]
    fn a_markdown_link_is_underlined_in_bone() {
        // (D6) La raya de un enlace web es hueso al 40 %, y no óxido: el óxido queda para lo elegido.
        let texto = "[enlace](https://x.dev)";
        en_dos_temas(|nombre| {
            let todo = colores(&pinta(texto, 60.0), (0.0, 0.0, DENTRO, 60.0));
            let fino = sobre(look::tinta(), SUBRAYA, look::alzado());
            assert!(cuantos(&todo, fino) > 30, "{nombre}");
            assert_eq!(cuantos(&todo, look::oxido()), 0, "{nombre}");
        });
        // Encima, el subrayado de iced cae en la misma fila y la llena: una sola raya, en tinta.
        let hueso = los_14().into_iter().find(|(n, _)| *n == "hueso");
        let _hueso = poner(hueso.expect("hueso").1);
        let fino = sobre(look::tinta(), SUBRAYA, Color::BLACK);
        let quieto = tras(texto, Point::new(500.0, 150.0), &[]).1;
        let encima = tras(texto, Point::new(15.0, 12.0), &[]).1;
        let raya = filas(&quieto, fino);
        assert_eq!(raya.len(), 1, "{raya:?}");
        assert_eq!(filas(&encima, fino), Vec::<u32>::new());
        let llena = filas(&encima, look::tinta());
        assert!(llena.contains(&raya[0]), "{llena:?} contra {raya:?}");
    }

    #[test]
    fn text_stops_at_68_characters() {
        let ancho = 900.0;
        fuentes();
        let tope = ANCHO_CH * crate::font::ancho("0", TEXT_FONT, LETRA);
        // Hasta dónde llega lo que no es la hoja.
        let llega = |texto: &str| {
            let p = pinta_en(texto, ancho, 120.0);
            (0..120)
                .flat_map(|y| (0..ancho as u32).map(move |x| (x, y)))
                .filter(|&(x, y)| !is(px(&p, ancho, x as f32, y as f32), look::alzado()))
                .map(|(x, _)| x as f32)
                .fold(0.0, f32::max)
        };
        let frase = "una frase que sigue ".repeat(20);
        for texto in [
            frase.clone(),
            format!("# {frase}"),
            format!("- {frase}"),
            format!("> {frase}"),
        ] {
            let llega = llega(&texto);
            assert!(
                llega <= tope && llega > tope * 0.85,
                "{texto:.12}: {llega} de {tope}"
            );
        }
        // El código va a todo lo ancho.
        assert!(llega("```\nx\n```") > ancho - 2.0);
    }

    #[test]
    fn it_reads_in_every_theme() {
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            let encima = |fondo| sobre(look::realce(), look::realce().a, fondo);
            let hoja = look::alzado();
            let cita = encima(hoja);
            let (texto, tinta, apagado) =
                (look().parrafo(LETRA).color, look::tinta(), look().apagado());
            for (que, color, fondo) in [
                ("texto", texto, hoja),
                ("título", look().titulo(HeadingLevel::H1).color, hoja),
                ("código en línea", tinta, encima(hoja)),
                ("cita", texto, cita),
                ("código en la cita", tinta, encima(cita)),
                ("código", tinta, look::negro()),
                ("lenguaje", apagado, look::negro()),
                (
                    "«Copiar» con el puntero",
                    apagado,
                    sobre(tinta, FONDO_ENCIMA, look::negro()),
                ),
                (
                    "«Copiar» presionado",
                    apagado,
                    sobre(tinta, FONDO_PRESION, look::negro()),
                ),
                ("ruta y viñeta", apagado, hoja),
                ("viñeta en la cita", apagado, cita),
                ("palomita", look::negro(), look::verde()),
            ] {
                let k = contraste(color, fondo);
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
        }
    }

    #[test]
    fn deep_quotes_still_read() {
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            for hondo in 1..=6 {
                let marcas = "> ".repeat(hondo);
                // Su número y su texto, contra el fondo que de verdad llevan: el de la esquina de su cita.
                let p = pinta(&format!("{marcas}8. MMM"), 40.0 + 24.0 * hondo as f32);
                let (x, y) = (14.0 * hondo as f32, 12.0 * hondo as f32);
                let fondo = colores(&p, (x, y, 1.0, 1.0))[0];
                for (que, donde) in [
                    ("número", (x, y, 18.0, 24.0)),
                    ("texto", (x + 26.0, y, 40.0, 24.0)),
                ] {
                    let k = lo_mas(&colores(&p, donde), fondo);
                    assert!(k >= 4.5, "{nombre}, {que}, {hondo}: {k}");
                }
            }
        }
    }

    #[test]
    fn a_huge_or_broken_body_still_draws() {
        let hondo = format!("{}x", "> ".repeat(60));
        let listas: String = (0..40)
            .map(|i| format!("{}- x\n", "  ".repeat(i)))
            .collect();
        let enorme = "Una frase con `código` y **negrita** (#12).\n\n".repeat(1500);
        assert!(enorme.len() > 64 * 1024);
        for texto in [
            "",
            "<!-- sin cerrar",
            "x\n\n<!-- sin cerrar\n\ny",
            "| a | b |\n|---|---|\n",
            "| a |\n|---|\n| b | c | d |\n",
            "```",
            "```json\n{",
            "    x",
            "> [!NOTE]",
            "> [!",
            "![](x.png)",
            "[](https://x.dev)",
            "99999999999999999999. x",
            "999999999. x\n1. y",
            "- [x]",
            "#",
            "\u{0}\u{feff}字 🦀 \u{202e}x",
            &"x".repeat(5000),
            &hondo,
            &listas,
            &enorme,
        ] {
            // En la vista previa y, angosta, hasta donde ya no cabe nada.
            pinta(texto, 80.0);
            let items = leer(&preparar(texto, REPO));
            for ancho in [120.0, 0.0] {
                render(
                    ver(&items, ancho, UI_FONT, 0.5, false, true),
                    Size::new(120.0, 80.0),
                );
            }
        }
        // Miles de citas o de listas, una dentro de otra, no acaban con la pila.
        for marca in [">", "- ", "1. "] {
            let hondo = format!("hola\n\n{}x", marca.repeat(64 * 1024 / marca.len()));
            pinta(&hondo, 80.0);
        }
        // Lo de antes de un comentario sin cerrar se dibuja.
        let visto = pinta("hola\n\n<!-- sin cerrar\n\nadiós", 80.0);
        let filas = |a: usize, b: usize| {
            visto[a * 4 * DENTRO as usize..b * 4 * DENTRO as usize]
                .chunks(4)
                .any(|p| p[0] > 60)
        };
        assert!(filas(0, 24) && !filas(24, 80));
    }
}
