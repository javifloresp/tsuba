//! Un tema: de una paleta de Alacritty a todos los colores de Tsuba (diseño «Temas y Aspecto», §4).

use iced::{Color, Theme, theme};
use toml::{Table, Value};
use tsuba_term::{HUESO, Palette, Rgb};

use crate::look::{MARCO, sobre};

/// Los ocho nombres de `[colors.normal]` y `[colors.bright]`, en el orden de la paleta ANSI.
const NOMBRES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];
const ROJO: usize = 1;
const VERDE: usize = 2;
const AMARILLO: usize = 3;

/// El contraste mínimo de un texto (WCAG AA).
const LEGIBLE: f32 = 4.5;
/// Los pasos de «legible» entre un color y la tinta: del 2 % cada uno.
const PASOS: u8 = 50;
/// La distancia (CIEDE2000) desde la que dos estados se distinguen de un vistazo (T5).
const DISTINTOS: f32 = 10.0;
/// Lo menos que baja la opacidad de la placa en un tema claro: sobre un fondo oscuro, con menos el texto no se lee.
pub const OPACIDAD_CLARO: f32 = 0.94;

/// Los colores que trae el archivo de un tema, tal cual. Lo que falta, o no es un color, queda en `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paleta {
    pub fondo: Color,
    pub tinta: Color,
    pub cursor: Option<Color>,
    pub cursor_texto: Option<Color>,
    pub seleccion_fondo: Option<Color>,
    pub seleccion_tinta: Option<Color>,
    pub normal: [Option<Color>; 8],
    pub brillante: [Option<Color>; 8],
}

impl Paleta {
    /// El normal `i`; si falta, el brillante, y si faltan los dos, la tinta.
    fn normal(&self, i: usize) -> Color {
        self.normal[i].or(self.brillante[i]).unwrap_or(self.tinta)
    }

    /// El brillante `i`; si falta, el normal, y si faltan los dos, la tinta.
    fn brillante(&self, i: usize) -> Color {
        self.brillante[i].or(self.normal[i]).unwrap_or(self.tinta)
    }
}

/// Todos los colores de la app, uno por rol. Las líneas, el borde y la palabra son translúcidos; lo demás, opaco.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tema {
    pub fondo: Color,
    pub tinta: Color,
    /// Las hojas; con `look::MARCO` de tinta, el marco.
    pub superficie: Color,
    /// El acento de relleno: la máscara de la marca, el cursor, las barras.
    pub acento: Color,
    pub acento_texto: Color,
    /// El punto del agente que trabaja: el acento, si no se confunde con `verde` (T15).
    pub trabajando: Color,
    pub trabajando_texto: Color,
    pub tenue: Color,
    /// Entre `tenue` y la tinta, más cerca de `tenue`.
    pub apagado: Color,
    /// Entre `tenue` y la tinta, más cerca de la tinta.
    pub suave: Color,
    pub linea_suave: Color,
    pub linea: Color,
    pub linea_fuerte: Color,
    /// El borde de la placa.
    pub borde: Color,
    /// La palabra fantasma de un dossier.
    pub palabra: Color,
    /// El fondo del aviso al volver.
    pub aviso: Color,
    /// El agente que terminó.
    pub verde: Color,
    /// El agente que espera.
    pub ambar: Color,
    /// Lo que falló y lo que no tiene vuelta atrás.
    pub peligro: Color,
    pub claro: bool,
    pub rejilla: Palette,
    /// Cuántos de tenue, acento, verde, ámbar y peligro se acercaron a la tinta para leerse (`legible`).
    pub ajustados: u8,
}

impl Tema {
    /// El tema de fábrica, escrito a mano: no sale de las reglas de `de`.
    pub fn hueso() -> Tema {
        let tinta = Color::from_rgb8(0xcd, 0xc4, 0xba);
        let oxido = Color::from_rgb8(0xce, 0x5e, 0x32);
        Tema {
            fondo: Color::BLACK,
            tinta,
            superficie: Color::from_rgb8(0x16, 0x12, 0x11),
            acento: oxido,
            acento_texto: oxido,
            trabajando: oxido,
            trabajando_texto: oxido,
            tenue: Color::from_rgb8(0x80, 0x7a, 0x73),
            apagado: Color::from_rgb8(0x95, 0x8f, 0x87),
            suave: Color::from_rgb8(0xb0, 0xa9, 0xa0),
            linea_suave: Color { a: 0.13, ..tinta },
            linea: Color { a: 0.26, ..tinta },
            linea_fuerte: Color { a: 0.42, ..tinta },
            borde: Color::from_rgba8(214, 192, 176, 0.36),
            palabra: Color { a: 0.16, ..tinta },
            aviso: Color::from_rgb8(0x0a, 0x0a, 0x0a),
            verde: Color::from_rgb8(0x8c, 0x9a, 0x6e),
            ambar: Color::from_rgb8(0xc9, 0xa4, 0x5c),
            peligro: oxido,
            claro: false,
            rejilla: HUESO,
            ajustados: 0,
        }
    }

    /// El tema que sale de una paleta (diseño §4).
    pub fn de(p: &Paleta) -> Tema {
        let Paleta { fondo, tinta, .. } = *p;
        let superficie = sobre(tinta, 0.06, fondo);
        let claro = superficie.relative_luminance() > 0.4;
        // El texto se mide contra el marco, el más exigente de los tres fondos donde vive la interfaz: lo que se lee
        // ahí se lee también en la superficie y en la terminal. Los renglones resaltados llevan más tinta (13 %) y ahí
        // baja de 4.5:1: es una excepción aceptada (§4). En claros, sobre negro, el peor escritorio para ellos.
        let marco = sobre(tinta, MARCO, superficie);
        let visto = if claro {
            sobre(marco, OPACIDAD_CLARO, Color::BLACK)
        } else {
            marco
        };
        let texto = |c| legible(c, visto, tinta);

        // El cursor es el acento si se distingue de la tinta y de la superficie.
        let cursor = p
            .cursor
            .filter(|&c| contraste(c, tinta) > 1.5 && contraste(c, superficie) > 3.0);
        let acento = cursor.unwrap_or(p.brillante(ROJO));

        let (tenue, tenue_movido) = texto(p.brillante(0));
        let (acento_texto, acento_movido) = texto(acento);
        let (verde, verde_movido) = texto(p.normal(VERDE));
        let (ambar, ambar_movido) = texto(p.normal(AMARILLO));
        let (peligro, peligro_movido) = texto(p.normal(ROJO));
        let trabajando = if distancia(acento, verde) < DISTINTOS {
            p.brillante(ROJO)
        } else {
            acento
        };

        let rejilla = Palette {
            fg: rgb(tinta),
            bg: rgb(fondo),
            cursor: rgb(acento),
            // La letra del cursor va con su color: si el acento salió del rojo, ya no le toca.
            cursor_text: rgb(cursor.and(p.cursor_texto).unwrap_or(fondo)),
            selection_bg: rgb(p.seleccion_fondo.unwrap_or(sobre(tinta, 0.13, fondo))),
            selection_fg: rgb(p.seleccion_tinta.unwrap_or(tinta)),
            ansi: std::array::from_fn(|i| {
                rgb(if i < 8 {
                    p.normal(i)
                } else {
                    p.brillante(i - 8)
                })
            }),
        };
        let movidos = [
            tenue_movido,
            acento_movido,
            verde_movido,
            ambar_movido,
            peligro_movido,
        ];

        Tema {
            fondo,
            tinta,
            superficie,
            acento,
            acento_texto,
            trabajando,
            trabajando_texto: texto(trabajando).0,
            tenue,
            apagado: sobre(tinta, 0.25, tenue),
            suave: sobre(tinta, 0.6, tenue),
            linea_suave: Color { a: 0.13, ..tinta },
            linea: Color { a: 0.26, ..tinta },
            linea_fuerte: Color { a: 0.42, ..tinta },
            borde: Color { a: 0.36, ..tinta },
            palabra: Color {
                a: if claro { 0.09 } else { 0.14 },
                ..tinta
            },
            aviso: superficie,
            verde,
            ambar,
            peligro,
            claro,
            rejilla,
            ajustados: movidos.map(u8::from).iter().sum(),
        }
    }

    /// El tema de iced, para lo que pinta iced y no la app. Con hueso, el de siempre.
    pub fn para_iced(&self) -> Theme {
        if *self == Tema::hueso() {
            return Theme::Dark;
        }
        let paleta = theme::Palette {
            background: self.superficie,
            text: self.tinta,
            primary: self.acento,
            success: self.verde,
            warning: self.ambar,
            danger: self.peligro,
        };
        Theme::custom("Tsuba", paleta)
    }
}

/// Lee un tema de Alacritty. Sin `background` o `foreground` válidos en `[colors.primary]` no hay tema; cualquier otro
/// color que falte o no se entienda (Alacritty admite `CellForeground` en el cursor) queda en `None`.
pub fn leer(texto: &str) -> Result<Paleta, String> {
    let archivo: Table =
        toml::from_str(texto).map_err(|err| format!("no es TOML válido: {}", err.message()))?;
    let valor = |tabla: &str, nombre: &str| archivo.get("colors")?.get(tabla)?.get(nombre);
    let opcional = |tabla: &str, nombre: &str| valor(tabla, nombre).and_then(color);
    let primario = |nombre: &str| {
        let v = valor("primary", nombre).ok_or_else(|| format!("falta colors.primary.{nombre}"))?;
        color(v).ok_or_else(|| format!("colors.primary.{nombre} no es un color: {v}"))
    };
    Ok(Paleta {
        fondo: primario("background")?,
        tinta: primario("foreground")?,
        cursor: opcional("cursor", "cursor"),
        cursor_texto: opcional("cursor", "text"),
        seleccion_fondo: opcional("selection", "background"),
        seleccion_tinta: opcional("selection", "text"),
        normal: NOMBRES.map(|n| opcional("normal", n)),
        brillante: NOMBRES.map(|n| opcional("bright", n)),
    })
}

/// Un color como lo escribe Alacritty: `#rrggbb` o `0xrrggbb`.
fn color(v: &Value) -> Option<Color> {
    let s = v.as_str()?;
    let hex = s.strip_prefix('#').or_else(|| s.strip_prefix("0x"))?;
    // `from_str_radix` acepta un signo: se revisan los dígitos.
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(Color::from_rgb8(r, g, b))
}

/// Los tres bytes de un color, sin su alfa.
fn rgb(c: Color) -> Rgb {
    let [r, g, b, _] = c.into_rgba8();
    [r, g, b]
}

/// La opacidad con la que se dibuja la placa: la pedida, que en un tema claro no baja de `OPACIDAD_CLARO`.
pub fn opacidad_efectiva(t: &Tema, pedida: f32) -> f32 {
    if t.claro {
        pedida.max(OPACIDAD_CLARO)
    } else {
        pedida
    }
}

/// `color` acercado a la tinta, de 2 % en 2 %, hasta leerse sobre `contra` (`LEGIBLE`), y si hubo que moverlo. Si ni la
/// tinta se lee, queda en la tinta.
pub fn legible(color: Color, contra: Color, tinta: Color) -> (Color, bool) {
    let acercado = |paso: u8| sobre(tinta, f32::from(paso) / f32::from(PASOS), color);
    let paso = (0..PASOS)
        .find(|&paso| contraste(acercado(paso), contra) >= LEGIBLE)
        .unwrap_or(PASOS);
    (acercado(paso), paso > 0)
}

/// El contraste de WCAG entre dos colores, de 1 a 21. No mira el alfa.
pub fn contraste(a: Color, b: Color) -> f32 {
    a.relative_contrast(b)
}

/// Qué tan distintos se ven dos colores: CIEDE2000, de 0 a unos 100. No mira el alfa.
pub fn distancia(a: Color, b: Color) -> f32 {
    ciede2000(lab(a), lab(b)) as f32
}

/// Un color sRGB en CIE L\*a\*b\*, con el blanco D65.
fn lab(c: Color) -> [f64; 3] {
    let [r, g, b, _] = c.into_linear().map(f64::from);
    let f = |t: f64| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (24389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
    let y = f(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
    let z = f((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// La diferencia CIEDE2000 entre dos colores en Lab, con las fórmulas y los nombres de Sharma, Wu y Dalal (2005).
fn ciede2000([l1, a1, b1]: [f64; 3], [l2, a2, b2]: [f64; 3]) -> f64 {
    let croma7 = |c: f64| (c.powi(7) / (c.powi(7) + 25f64.powi(7))).sqrt();
    let g = 0.5 * (1.0 - croma7((a1.hypot(b1) + a2.hypot(b2)) / 2.0));
    let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let tono = |a: f64, b: f64| b.atan2(a).to_degrees().rem_euclid(360.0);
    let (h1, h2) = (tono(a1, b1), tono(a2, b2));

    // El tono de un gris no existe: no aporta diferencia, y el medio es el del otro color.
    let gris = c1 * c2 == 0.0;
    let dh = if gris {
        0.0
    } else {
        (h2 - h1 + 180.0).rem_euclid(360.0) - 180.0
    };
    let h = if gris { h1 + h2 } else { h1 + dh / 2.0 };
    let (l, c) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);

    let coseno = |grados: f64| grados.to_radians().cos();
    let t = 1.0 - 0.17 * coseno(h - 30.0) + 0.24 * coseno(2.0 * h) + 0.32 * coseno(3.0 * h + 6.0)
        - 0.20 * coseno(4.0 * h - 63.0);
    let l50 = (l - 50.0).powi(2);
    let sl = 1.0 + 0.015 * l50 / (20.0 + l50).sqrt();
    let sc = 1.0 + 0.045 * c;
    let sh = 1.0 + 0.015 * c * t;
    let giro = 30.0 * (-((h.rem_euclid(360.0) - 275.0) / 25.0).powi(2)).exp();
    let rt = -(2.0 * giro).to_radians().sin() * 2.0 * croma7(c);

    let dl = (l2 - l1) / sl;
    let dc = (c2 - c1) / sc;
    let dh = 2.0 * (c1 * c2).sqrt() * (dh / 2.0).to_radians().sin() / sh;
    (dl * dl + dc * dc + dh * dh + rt * dc * dh).sqrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::look;

    /// Los temas de Javier menos hueso, el de fábrica, copiados de la carpeta de temas de Raccoon el 11-dic: el nombre;
    /// fondo, tinta, cursor, letra del cursor, fondo y letra de la selección; los ocho normales, y los ocho brillantes.
    /// Un «-» es un color que el archivo no trae.
    pub(crate) const TEMAS: [(&str, &str, &str, &str); 13] = [
        (
            "apache",
            "#140b09 #f6e7d2 #e2321c #fff4e6 #3a231c #f6e7d2",
            "#2b1a15 #e2321c #6e9a3c #f4b23a #8fa9b8 #b32416 #a9c4c9 #d4d7d9",
            "#9c8676 #f27a22 #8db552 #ffd15c #a9c0cc #d13a26 #c3d8dc #f1eee9",
        ),
        (
            "apple-dark",
            "#1c1c1e #f2f2f4 #0a84ff #ffffff #3a3a3c #f2f2f4",
            "#3a3a3c #ff6961 #4cd964 #ffb340 #6cb4ff #da8fff #70d7ff #f2f2f4",
            "#a1a1a8 #ff6961 #4cd964 #ffb340 #6cb4ff #da8fff #70d7ff #f2f2f4",
        ),
        (
            "apple-light",
            "#ffffff #1d1d1f #0a6ae6 #ffffff #d6e6fb #1d1d1f",
            "#1d1d1f #c20016 #1c7a35 #8f4a00 #0a5bc4 #8944ab #0071a4 #d1d1d6",
            "#5f5f66 #c20016 #1c7a35 #8f4a00 #0a5bc4 #8944ab #0071a4 #d1d1d6",
        ),
        (
            "aztlan",
            "#1b1612 #ede0c8 #3b4118 #ede0c8 #2b241e #ede0c8",
            "#352c25 #d9573b #7fb069 #e59a2b #4f9fcb #cc6889 #8a8d3e #d6cbb8",
            "#978a7a #d9573b #7fb069 #e59a2b #4f9fcb #cc6889 #8a8d3e #d6cbb8",
        ),
        (
            "cutlass",
            "#0c1513 #d9fce5 #36c858 #0b150c #192523 #d9fce5",
            "#2a3634 #d84a17 #25d34b #d5b575 #2ba4b4 #a71745 #55ecc8 #c5c9c8",
            "#868a87 #d84a17 #25d34b #d5b575 #2ba4b4 #a71745 #55ecc8 #c5c9c8",
        ),
        (
            "graphite",
            "#0f0f10 #ededed #f0883e #1a1206 #292929 #ededed",
            "- #ff8a80 #7ed492 #f2b56b #8fc4ff - - -",
            "#a8a8a8 #ff8a80 #7ed492 #f2b56b #8fc4ff - - -",
        ),
        (
            "impala",
            "#0a0b0c #fdf4c9 #d61706 #fdf8d8 #232429 #fdf4c9",
            "#232429 #d84a17 #36c858 #e29306 #44bbc4 #a71745 #47c9c5 #c5c8c9",
            "#969797 #d84a17 #36c858 #e29306 #44bbc4 #a71745 #47c9c5 #c5c8c9",
        ),
        (
            "placa",
            "#1c1c1a #ece7da #ece7da #1c1c1a #2a2926 #ece7da",
            "#34332f #d26e54 #8daa6b #cfae63 #7f9db0 #b07a92 #86b3a8 #cfcbc0",
            "#8e8b83 #d26e54 #8daa6b #cfae63 #7f9db0 #b07a92 #86b3a8 #cfcbc0",
        ),
        (
            "rocola",
            "#1e1f2a #f4f1f2 #ff2d46 #ffffff #33343e #f4f1f2",
            "#1e1f2a #ff2d46 #8fd694 #ffa95c #8aa4ff #d78bd9 #7fd1c8 #c9c6cf",
            "#4a4b5a #ff5a6d #a8e3ab #ffc08a #a9bcff #e5a8e6 #a1e0d9 #f4f1f2",
        ),
        (
            "sumi",
            "#000000 #cdc4ba #ce5e32 #000000 #1f1d1b #cdc4ba",
            "#1a1917 #c4553a #8c9a6e #c9a45c #7d93a8 #a8838f #84a39c #cdc4ba",
            "#807a73 #ce5e32 #a3b083 #d9b872 #96aabd #bd9aa5 #9bb8b1 #e8e1d8",
        ),
        (
            "terciopelo",
            "#17121a #efe3d0 #9c2f55 #f6e9ee #261e2a #efe3d0",
            "#2e2533 #e0607a #7dbe8e #e4be6a #7f95e0 #c77dd6 #6fc4c1 #d5ccd8",
            "#948a98 #e0607a #7dbe8e #e4be6a #7f95e0 #c77dd6 #6fc4c1 #d5ccd8",
        ),
        (
            "timbre",
            "#fdf8d8 #232429 #c71705 #fdf8d8 #fdf4c9 #232429",
            "#232429 #a70805 #164725 #c99836 #266677 #870428 #2797b5 #656866",
            "#656866 #a70805 #164725 #c99836 #266677 #870428 #2797b5 #656866",
        ),
        (
            "whittier",
            "#131418 #e6e1d3 #c8342a #fff4ec #22242a #e6e1d3",
            "#2a2c33 #e5534b #5fbf77 #e8b04b #5b8fd9 #c46bc0 #4fc2c9 #c9ccd2",
            "#8b8c93 #e5534b #5fbf77 #e8b04b #5b8fd9 #c46bc0 #4fc2c9 #c9ccd2",
        ),
    ];

    const AZTLAN: &str = "
[colors.bright]
black = '#978a7a'
red = '#d9573b'
green = '#7fb069'
yellow = '#e59a2b'
blue = '#4f9fcb'
magenta = '#cc6889'
cyan = '#8a8d3e'
white = '#d6cbb8'

[colors.cursor]
cursor = '#3b4118'
text = '#ede0c8'

[colors.normal]
black = '#352c25'
red = '#d9573b'
green = '#7fb069'
yellow = '#e59a2b'
blue = '#4f9fcb'
magenta = '#cc6889'
cyan = '#8a8d3e'
white = '#d6cbb8'

[colors.primary]
background = '#1b1612'
foreground = '#ede0c8'

[colors.selection]
background = '#2b241e'
text = '#ede0c8'
";

    const GRAPHITE: &str = "
[colors.bright]
black = '#a8a8a8'
red = '#ff8a80'
green = '#7ed492'
yellow = '#f2b56b'
blue = '#8fc4ff'

[colors.cursor]
cursor = '#f0883e'
text = '#1a1206'

[colors.normal]
red = '#ff8a80'
green = '#7ed492'
yellow = '#f2b56b'
blue = '#8fc4ff'

[colors.primary]
background = '#0f0f10'
foreground = '#ededed'

[colors.selection]
background = '#292929'
text = '#ededed'
";

    fn hex(s: &str) -> Color {
        color(&Value::from(s)).unwrap_or_else(|| panic!("«{s}» no es un color"))
    }

    fn colores<const N: usize>(s: &str) -> [Option<Color>; N] {
        let todos: Vec<_> = s.split(' ').map(|c| (c != "-").then(|| hex(c))).collect();
        todos.try_into().expect("otra cantidad de colores")
    }

    fn paleta(nombre: &str) -> Paleta {
        let (_, otros, normal, brillante) = TEMAS
            .into_iter()
            .find(|t| t.0 == nombre)
            .expect("no hay tal tema");
        let [
            fondo,
            tinta,
            cursor,
            cursor_texto,
            seleccion_fondo,
            seleccion_tinta,
        ] = colores(otros);
        Paleta {
            fondo: fondo.unwrap(),
            tinta: tinta.unwrap(),
            cursor,
            cursor_texto,
            seleccion_fondo,
            seleccion_tinta,
            normal: colores(normal),
            brillante: colores(brillante),
        }
    }

    /// El tema `nombre` de `TEMAS`.
    pub(crate) fn tema(nombre: &str) -> Tema {
        Tema::de(&paleta(nombre))
    }

    /// Los 14: hueso y los de `TEMAS`.
    pub(crate) fn los_14() -> Vec<(&'static str, Tema)> {
        let mut todos = vec![("hueso", Tema::hueso())];
        todos.extend(TEMAS.map(|t| (t.0, tema(t.0))));
        todos
    }

    /// Los colores que se usan como texto.
    fn textos(t: &Tema) -> [(&'static str, Color); 6] {
        [
            ("tenue", t.tenue),
            ("acento_texto", t.acento_texto),
            ("trabajando_texto", t.trabajando_texto),
            ("verde", t.verde),
            ("ambar", t.ambar),
            ("peligro", t.peligro),
        ]
    }

    #[test]
    fn iced_follows_the_theme() {
        // Con hueso, iced pinta lo de siempre.
        assert_eq!(Tema::hueso().para_iced(), Theme::Dark);
        for (nombre, t) in los_14().into_iter().skip(1) {
            let iced = t.para_iced();
            assert_eq!(iced.palette().text, t.tinta, "{nombre}");
            let e = iced.extended_palette();
            assert_eq!(e.background.base.color, t.superficie, "{nombre}");
            assert_eq!(e.is_dark, !t.claro, "{nombre}");
        }
    }

    #[test]
    fn hueso_is_todays_look() {
        let esperado = Tema {
            fondo: look::NEGRO,
            tinta: look::INK,
            superficie: look::ALZADO,
            acento: look::RUST,
            acento_texto: look::RUST,
            trabajando: look::RUST,
            trabajando_texto: look::RUST,
            tenue: look::DIM,
            apagado: look::MUTED,
            suave: look::SOFT_INK,
            linea_suave: look::LINE_SOFT,
            linea: look::LINE,
            linea_fuerte: look::LINE_STRONG,
            borde: look::BORDE,
            palabra: look::PALABRA_COLOR,
            aviso: look::FONDO_AVISO,
            verde: look::GREEN,
            ambar: look::AMBER,
            peligro: look::RUST,
            claro: false,
            rejilla: HUESO,
            ajustados: 0,
        };
        assert_eq!(Tema::hueso(), esperado);
    }

    #[test]
    fn reads_an_alacritty_theme() {
        let p = leer(AZTLAN).unwrap();
        assert_eq!(p.fondo, Color::from_rgb8(0x1b, 0x16, 0x12));
        assert_eq!(p.tinta, Color::from_rgb8(0xed, 0xe0, 0xc8));
        assert_eq!(p.cursor, Some(Color::from_rgb8(0x3b, 0x41, 0x18)));
        assert_eq!(p.normal[6], Some(Color::from_rgb8(0x8a, 0x8d, 0x3e)));
        assert_eq!(p.brillante[0], Some(Color::from_rgb8(0x97, 0x8a, 0x7a)));
        // Y lo demás, contra la tabla.
        assert_eq!(p, paleta("aztlan"));
    }

    #[test]
    fn a_theme_without_primary_is_an_error() {
        let error = |texto: &str| leer(texto).unwrap_err();
        assert_eq!(
            error("[colors.normal]\nred = '#ff0000'"),
            "falta colors.primary.background"
        );
        assert_eq!(
            error("[colors.primary]\nbackground = '#000000'"),
            "falta colors.primary.foreground"
        );
        assert_eq!(
            error("[colors.primary]\nbackground = 'negro'\nforeground = '#ffffff'"),
            "colors.primary.background no es un color: \"negro\""
        );
        assert!(error("[colors").starts_with("no es TOML válido: "));
    }

    #[test]
    fn colors_are_read_like_alacritty() {
        let p = leer(
            "[colors.primary]\nbackground = '0x102030'\nforeground = '#FFeedd'\n\
             [colors.cursor]\ncursor = 'CellForeground'\n\
             [colors.normal]\nred = '#+12345'\ngreen = '#fff'\nblue = 7",
        )
        .unwrap();
        assert_eq!(p.fondo, Color::from_rgb8(0x10, 0x20, 0x30));
        assert_eq!(p.tinta, Color::from_rgb8(0xff, 0xee, 0xdd));
        // Fuera de `primary`, lo que no es un color es como si faltara.
        assert_eq!(p.cursor, None);
        assert_eq!(p.normal, [None; 8]);
    }

    #[test]
    fn distance_matches_the_reference() {
        // Pares de Sharma et al. (2005), tabla 1.
        let pares = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            (
                [2.0776, 0.0795, -1.1350],
                [0.9033, -0.0636, -0.5514],
                0.9082,
            ),
            (
                [60.2574, -34.0099, 36.2677],
                [60.4626, -34.1751, 39.4387],
                1.2644,
            ),
        ];
        for (a, b, esperada) in pares {
            for d in [ciede2000(a, b), ciede2000(b, a)] {
                assert!((d - esperada).abs() < 1e-4, "{a:?} y {b:?}: {d}");
            }
        }
        // De sRGB a Lab: el blanco no tiene croma, y el rojo puro es (53.24, 80.09, 67.20).
        assert!((distancia(Color::WHITE, Color::BLACK) - 100.0).abs() < 1e-2);
        let rojo = lab(Color::from_rgb8(255, 0, 0));
        for (v, esperado) in rojo.into_iter().zip([53.24, 80.09, 67.20]) {
            assert!((v - esperado).abs() < 0.01, "{rojo:?}");
        }
    }

    #[test]
    fn the_cursor_is_the_accent_when_it_shows() {
        assert_eq!(tema("rocola").acento, hex("#ff2d46"));
        assert_eq!(tema("whittier").acento, hex("#c8342a"));
    }

    #[test]
    fn a_dim_cursor_falls_back_to_bright_red() {
        assert_eq!(tema("aztlan").acento, hex("#d9573b"));
        assert_eq!(tema("placa").acento, hex("#d26e54"));
        assert_eq!(tema("terciopelo").acento, hex("#e0607a"));
    }

    #[test]
    fn missing_colors_fill_in() {
        let p = leer(GRAPHITE).unwrap();
        assert_eq!(p, paleta("graphite"));
        let tinta = [0xed; 3];
        let ansi = Tema::de(&p).rejilla.ansi;
        // El negro sale del brillante; magenta, cian y blanco faltan en los dos.
        assert_eq!(ansi[0], [0xa8; 3]);
        assert_eq!(ansi[5..8], [tinta; 3]);
        assert_eq!(ansi[13..], [tinta; 3]);

        // Con lo obligatorio nada más: un brillante que falta sale del normal, el acento del rojo, la letra del cursor
        // del fondo, y la selección de la tinta al 13 % (237 y 15 dan 43.9).
        let p = leer(
            "[colors.primary]\nbackground = '#0f0f0f'\nforeground = '#ededed'\n\
             [colors.normal]\nred = '#ff8a80'",
        )
        .unwrap();
        let t = Tema::de(&p);
        assert_eq!(t.rejilla.ansi[9], [0xff, 0x8a, 0x80]);
        assert_eq!(t.acento, hex("#ff8a80"));
        assert_eq!(t.rejilla.cursor_text, [0x0f; 3]);
        assert_eq!(t.rejilla.selection_bg, [44; 3]);
        assert_eq!(t.rejilla.selection_fg, tinta);
    }

    #[test]
    fn tones_come_from_the_ink() {
        // Aztlan, calculado aparte: su tenue se acerca un 14 % a la tinta para leerse en el marco, y las mezclas salen
        // de él.
        let t = tema("aztlan");
        assert_eq!(rgb(t.superficie), [40, 34, 29]);
        assert_eq!(rgb(t.tenue), [163, 150, 133]);
        assert_eq!(rgb(t.apagado), [182, 169, 150]);
        assert_eq!(rgb(t.suave), [207, 194, 173]);
        assert_eq!(t.aviso, t.superficie);
        for (c, alfa) in [
            (t.linea_suave, 0.13),
            (t.linea, 0.26),
            (t.linea_fuerte, 0.42),
            (t.borde, 0.36),
            (t.palabra, 0.14),
        ] {
            assert_eq!(c, Color { a: alfa, ..t.tinta });
        }
        assert_eq!(tema("timbre").palabra.a, 0.09);
    }

    #[test]
    fn light_themes_are_light() {
        assert!(tema("apple-light").claro);
        assert!(tema("timbre").claro);
        assert!(!tema("aztlan").claro);
    }

    #[test]
    fn light_themes_keep_their_plate_opaque() {
        let (claro, oscuro) = (tema("timbre"), tema("aztlan"));
        assert_eq!(opacidad_efectiva(&claro, 0.55), 0.94);
        assert_eq!(opacidad_efectiva(&claro, 1.0), 1.0);
        assert_eq!(opacidad_efectiva(&oscuro, 0.55), 0.55);
    }

    #[test]
    fn every_text_passes_on_the_three_grounds() {
        // Sin hueso, que va escrito a mano.
        for (nombre, t) in los_14().into_iter().skip(1) {
            let marco = sobre(t.tinta, 0.07, t.superficie);
            for (donde, fondo) in [
                ("marco", marco),
                ("superficie", t.superficie),
                ("terminal", t.fondo),
            ] {
                let visto = if t.claro {
                    sobre(fondo, 0.94, Color::BLACK)
                } else {
                    fondo
                };
                for (rol, c) in textos(&t) {
                    let k = contraste(c, visto);
                    assert!(k >= 4.5, "{nombre}, {rol} en {donde}: {k}");
                }
            }
        }
    }

    #[test]
    fn legible_stops_as_soon_as_it_reads() {
        let (negro, blanco) = (Color::BLACK, Color::WHITE);
        let gris = Color::from_rgb8(0x80, 0x80, 0x80);
        assert_eq!(legible(gris, negro, blanco), (gris, false));
        // El gris que apenas se lee sobre negro es #757575: de #000000, un 46 %.
        let (c, movido) = legible(negro, negro, blanco);
        assert_eq!((rgb(c), movido), ([117; 3], true));
        // Si ni la tinta se lee, la tinta.
        let tinta = Color::from_rgb8(0x33, 0x33, 0x33);
        assert_eq!(legible(negro, negro, tinta), (tinta, true));
    }

    #[test]
    fn counts_the_five_text_colors_it_moved() {
        // Medido aparte. Cutlass mueve también el «trabajando» de texto, que no cuenta.
        for (nombre, cuantos) in [
            ("graphite", 0),
            ("cutlass", 2),
            ("aztlan", 3),
            ("timbre", 3),
        ] {
            assert_eq!(tema(nombre).ajustados, cuantos, "{nombre}");
        }
        let t = tema("cutlass");
        assert_ne!(t.trabajando_texto, t.trabajando);
    }

    #[test]
    fn every_theme_keeps_its_states() {
        for (nombre, t) in los_14() {
            let estados = [
                ("verde", t.verde),
                ("ambar", t.ambar),
                ("peligro", t.peligro),
                ("tinta", t.tinta),
            ];
            for (i, (a, ca)) in estados.into_iter().enumerate() {
                for (b, cb) in estados.into_iter().skip(i + 1) {
                    let d = distancia(ca, cb);
                    assert!(d >= 10.0, "{nombre}, {a} y {b}: {d}");
                }
            }
        }
    }

    #[test]
    fn working_never_looks_done() {
        let t = tema("cutlass");
        assert_eq!(t.trabajando, hex("#d84a17"));
        assert_eq!(t.acento, hex("#36c858"));
        let t = tema("apple-light");
        assert_eq!(t.trabajando, t.acento);
        for (nombre, t) in los_14() {
            let d = distancia(t.trabajando, t.verde);
            assert!(d >= 10.0, "{nombre}: {d}");
        }
    }

    #[test]
    fn danger_is_the_theme_red() {
        // Su rojo, #c20016, con el 4 % de tinta que le falta para leerse en el marco; no el acento, que es azul.
        assert_eq!(rgb(tema("apple-light").peligro), [187, 1, 22]);
    }

    #[test]
    fn the_grid_palette_is_the_themes() {
        for (nombre, ..) in TEMAS.into_iter().filter(|t| t.0 != "graphite") {
            let (p, r) = (paleta(nombre), tema(nombre).rejilla);
            assert_eq!((r.bg, r.fg), (rgb(p.fondo), rgb(p.tinta)), "{nombre}");
            let suyos = p.normal.into_iter().chain(p.brillante);
            for (i, (c, suyo)) in r.ansi.into_iter().zip(suyos).enumerate() {
                assert_eq!(Some(c), suyo.map(rgb), "{nombre}, color {i}");
            }
            assert_eq!(Some(r.selection_bg), p.seleccion_fondo.map(rgb), "{nombre}");
            assert_eq!(Some(r.selection_fg), p.seleccion_tinta.map(rgb), "{nombre}");
        }
        // El cursor es el acento, y su letra va con él (T11).
        let r = tema("aztlan").rejilla;
        assert_eq!(r.cursor, [0xd9, 0x57, 0x3b]);
        assert_eq!(r.cursor_text, [0x1b, 0x16, 0x12]);
        let r = tema("rocola").rejilla;
        assert_eq!(r.cursor, [0xff, 0x2d, 0x46]);
        assert_eq!(r.cursor_text, [0xff, 0xff, 0xff]);
        // Un cursor que se ve pero no trae letra: la letra es el fondo.
        let sin_letra = Paleta {
            cursor_texto: None,
            ..paleta("rocola")
        };
        let r = Tema::de(&sin_letra).rejilla;
        assert_eq!(r.cursor, [0xff, 0x2d, 0x46]);
        assert_eq!(r.cursor_text, [0x1e, 0x1f, 0x2a]);
    }
}
