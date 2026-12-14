//! La estética del marco: colores, tiempos y curvas de ryoku.dev, y la fuente de la interfaz.

use std::cell::RefCell;
use std::time::Duration;

use iced::font::{self, Weight};
use iced::{Color, Font};

use crate::tema::{Tema, contraste};

thread_local! {
    /// El tema activo. La interfaz se arma y se dibuja en un solo hilo; en cualquier otro es siempre hueso, así que lo
    /// que corre fuera no lee colores de aquí.
    static TEMA: RefCell<Tema> = RefCell::new(Tema::hueso());
}

/// El tema activo, entero. Para un solo color está su función, que no lo copia todo.
pub fn tema() -> Tema {
    TEMA.with_borrow(|t| *t)
}

/// Pone el tema activo de este hilo.
pub fn poner_tema(t: Tema) {
    TEMA.set(t);
}

/// La tinta: el texto.
pub fn tinta() -> Color {
    TEMA.with_borrow(|t| t.tinta)
}

/// Tenue: etiquetas, íconos inertes y avisos de configuración.
pub fn tenue() -> Color {
    TEMA.with_borrow(|t| t.tenue)
}

/// Apagado, entre la tinta y `tenue`: el `--muted` del boceto, para las etiquetas de las hojas.
pub fn apagado() -> Color {
    TEMA.with_borrow(|t| t.apagado)
}

/// Entre la tinta y `apagado`: el `--dim` de los bocetos, para el lema de un proyecto y los datos menos
/// importantes de una tabla.
pub fn suave() -> Color {
    TEMA.with_borrow(|t| t.suave)
}

/// El fondo del tema: el texto sobre la pastilla (`--negro` del boceto), opaco, para que la tinta no se vea a través
/// de las letras (M3).
pub fn negro() -> Color {
    TEMA.with_borrow(|t| t.fondo)
}

/// La superficie: el fondo de las hojas (`--alzado` del boceto del dossier), la placa opaca.
pub fn alzado() -> Color {
    TEMA.with_borrow(|t| t.superficie)
}

/// La línea suave.
pub fn linea_suave() -> Color {
    TEMA.with_borrow(|t| t.linea_suave)
}

/// La línea de los botones y los campos: entre la suave y la marcada.
pub fn linea() -> Color {
    TEMA.with_borrow(|t| t.linea)
}

/// La línea marcada.
pub fn linea_fuerte() -> Color {
    TEMA.with_borrow(|t| t.linea_fuerte)
}

/// El borde de 1 px de la placa.
pub fn borde() -> Color {
    TEMA.with_borrow(|t| t.borde)
}

/// El acento de relleno: la máscara de la marca.
pub fn acento() -> Color {
    TEMA.with_borrow(|t| t.acento)
}

/// El acento de texto: los enlaces, la selección de los campos y el aviso de confirmación.
pub fn oxido() -> Color {
    TEMA.with_borrow(|t| t.acento_texto)
}

/// El punto del agente que trabaja.
pub fn trabajando() -> Color {
    TEMA.with_borrow(|t| t.trabajando)
}

/// La palabra del agente que trabaja.
pub fn trabajando_texto() -> Color {
    TEMA.with_borrow(|t| t.trabajando_texto)
}

/// Lo que falló y lo que no tiene vuelta atrás.
pub fn peligro() -> Color {
    TEMA.with_borrow(|t| t.peligro)
}

/// Ámbar: el agente que espera (spec 6.2).
pub fn ambar() -> Color {
    TEMA.with_borrow(|t| t.ambar)
}

/// Verde: el agente que terminó (spec 6.2).
pub fn verde() -> Color {
    TEMA.with_borrow(|t| t.verde)
}

/// La palabra fantasma de un dossier.
pub fn palabra() -> Color {
    TEMA.with_borrow(|t| t.palabra)
}

/// El fondo del aviso al volver.
pub fn aviso() -> Color {
    TEMA.with_borrow(|t| t.aviso)
}

/// La opacidad de fábrica de la placa: la de los `tooltip` del riel y la de la letra de un chip oprimido, que no siguen
/// a la del usuario.
pub const OPACIDAD: f32 = 0.86;

/// La superficie con la opacidad `opacity`: los `tooltip`, las capas y la ventana de ajustes.
pub fn placa(opacity: f32) -> Color {
    Color {
        a: opacity,
        ..alzado()
    }
}

/// La tinta que lleva el marco sobre la superficie. Contra ese tono se mide el texto de un tema (`Tema::de`).
pub const MARCO: f32 = 0.07;

/// El encabezado, el riel y las orillas (Javier, 11-dic): la superficie con `MARCO` de tinta, para que la terminal se
/// distinga sin líneas.
pub fn marco(opacity: f32) -> Color {
    Color {
        a: opacity,
        ..sobre(tinta(), MARCO, alzado())
    }
}

/// El fondo de la terminal: el de su rejilla, con la misma opacidad que el marco.
pub fn terminal(opacity: f32) -> Color {
    let [r, g, b] = TEMA.with_borrow(|t| t.rejilla.bg);
    Color::from_rgba8(r, g, b, opacity)
}

/// El fondo de una capa: la placa al 97 %, como `.agent` del boceto.
pub fn capa() -> Color {
    placa(0.97)
}

/// La tinta al 8 %: el fondo de una pastilla de la barra y de lo que está bajo el puntero (`--velo` del boceto de la
/// barra).
pub fn realce() -> Color {
    Color { a: 0.08, ..tinta() }
}

/// El fondo del agente que pide permiso en la barra: ámbar al 16 % (`.ag.pide` del boceto). Encima va `ambar`, que se
/// lee así en los 14 temas (`status::tests::the_bar_reads_in_every_theme`).
pub fn fondo_ambar() -> Color {
    Color { a: 0.16, ..ambar() }
}

/// La tarea de un plan que espera a la persona (`.actual.espera` del boceto del plan): ámbar al 28 % sobre la terminal,
/// y su borde, al 60 %. Opacos: debajo está la superficie de la tarjeta, no la terminal. En los temas donde `ambar` no
/// se leería encima, al 24 %.
pub fn fondo_espera() -> Color {
    let al = |alpha| sobre(ambar(), alpha, terminal(1.0));
    let fondo = al(0.28);
    if contraste(ambar(), fondo) < 4.5 {
        return al(0.24);
    }
    fondo
}

pub fn borde_espera() -> Color {
    sobre(ambar(), 0.6, fondo_espera())
}

/// El borde de 1 px de una hoja (salir, el cajón, el panel del proyecto, la capa de GitHub): `borde` sobre `alzado`, ya
/// mezclado. Opaco: iced no compone un borde translúcido sobre el fondo de su caja sino sobre lo de debajo, y por él se
/// vería la terminal.
pub fn filo() -> Color {
    let borde = borde();
    sobre(borde, borde.a, alzado())
}

/// El kanji de una cara (`caras::dibujar`): la tinta al 62 % sobre la superficie (`.kanji` del boceto marco v2), y la
/// encendida al 92 %. Opacos: con la placa translúcida, el escritorio no se ve a través de la letra.
pub fn kanji() -> Color {
    sobre(tinta(), 0.62, alzado())
}

pub fn kanji_on() -> Color {
    sobre(tinta(), 0.92, alzado())
}

/// El kanji del proyecto detrás del grabado del resumen (`.bk` del boceto del dossier): la tinta al 4.5 % sobre
/// `alzado`, ya mezclada y opaca, como `kanji`.
pub fn kanji_tenue() -> Color {
    sobre(tinta(), 0.045, alzado())
}

/// Lo que va sobre la pastilla hueso del renglón elegido del cajón (`.op.on` del boceto del cajón): `negro` al 80 %
/// (el kanji de la cara), al 65 % (el valor) y al 45 % (la marca «//») sobre la tinta, ya mezclado. Opacos, como
/// `kanji`.
pub fn kanji_en_pastilla() -> Color {
    sobre(negro(), 0.8, tinta())
}

pub fn valor_en_pastilla() -> Color {
    sobre(negro(), 0.65, tinta())
}

pub fn marca_en_pastilla() -> Color {
    sobre(negro(), 0.45, tinta())
}

/// Los colores de hueso, fijos: contra ellos comparan las pruebas. La app no los ve, así que un uso que se escape no
/// compila (T6).
#[cfg(test)]
mod hueso {
    use super::*;

    pub const PLACA: Color = Color::from_rgba8(22, 18, 17, 0.86);
    pub const ALZADO: Color = Color { a: 1.0, ..PLACA };
    pub const LAYER: Color = Color { a: 0.97, ..PLACA };
    pub const BORDE: Color = Color::from_rgba8(214, 192, 176, 0.36);
    pub const FILO: Color = sobre(BORDE, BORDE.a, ALZADO);
    pub const INK: Color = Color::from_rgb8(0xcd, 0xc4, 0xba);
    pub const NEGRO: Color = Color::from_rgb8(0, 0, 0);
    pub const RUST: Color = Color::from_rgb8(0xce, 0x5e, 0x32);
    pub const AMBER: Color = Color::from_rgb8(0xc9, 0xa4, 0x5c);
    pub const GREEN: Color = Color::from_rgb8(0x8c, 0x9a, 0x6e);
    pub const DIM: Color = Color::from_rgb8(0x80, 0x7a, 0x73);
    pub const MUTED: Color = Color::from_rgb8(0x95, 0x8f, 0x87);
    pub const SOFT_INK: Color = Color::from_rgb8(0xb0, 0xa9, 0xa0);
    pub const LINE_SOFT: Color = Color { a: 0.13, ..INK };
    pub const LINE: Color = Color { a: 0.26, ..INK };
    pub const LINE_STRONG: Color = Color { a: 0.42, ..INK };
    pub const PALABRA_COLOR: Color = Color { a: 0.16, ..INK };
    pub const FONDO_AVISO: Color = Color::from_rgb8(10, 10, 10);
    pub const KANJI: Color = sobre(INK, 0.62, PLACA);
    pub const KANJI_ON: Color = sobre(INK, 0.92, PLACA);
    pub const KANJI_TENUE: Color = sobre(INK, 0.045, PLACA);
    pub const KANJI_EN_PASTILLA: Color = sobre(NEGRO, 0.8, INK);
    pub const VALOR_EN_PASTILLA: Color = sobre(NEGRO, 0.65, INK);
    pub const MARCA_EN_PASTILLA: Color = sobre(NEGRO, 0.45, INK);
}
#[cfg(test)]
pub use hueso::*;

/// `c` al `alpha` sobre el RGB de `fondo`, ya mezclado: un color opaco.
pub const fn sobre(c: Color, alpha: f32, fondo: Color) -> Color {
    Color {
        r: c.r * alpha + fondo.r * (1.0 - alpha),
        g: c.g * alpha + fondo.g * (1.0 - alpha),
        b: c.b * alpha + fondo.b * (1.0 - alpha),
        a: 1.0,
    }
}

/// Cambios de color, y lo que tardan en apagarse la tipografía grande y las líneas de la hoja que sale (`hojas.rs`).
pub const SNAP: Duration = Duration::from_millis(90);
/// Desplazamientos.
pub const MOVE: Duration = Duration::from_millis(170);
/// Fundidos.
pub const SWAP: Duration = Duration::from_millis(210);

/// Los tiempos que eligió Javier para todo el sistema (14-dic): rápido, medio y lento. Por ahora solo los usa el
/// registro del consumo (`registro_vista`); lo demás sigue en `SNAP`, `MOVE` y `SWAP`.
pub const RAPIDO: Duration = Duration::from_millis(120);
pub const MEDIO: Duration = Duration::from_millis(180);
pub const LENTO: Duration = Duration::from_millis(220);

/// Lo que sube una capa al entrar, en px: empieza así de abajo y llega a su lugar con el fundido (`.agent` del
/// boceto, `translateY(10px)`).
pub const LAYER_RISE: f32 = 10.0;

/// `c` con su alfa escalado por `alpha`, acotado a [0, 1]: así se funde una capa, color por color, sin opacidad de
/// grupo.
pub fn fade(c: Color, alpha: f32) -> Color {
    Color {
        a: c.a * alpha.clamp(0.0, 1.0),
        ..c
    }
}

/// `cubic-bezier(.215, .61, .355, 1)`. Es una `fn` libre porque `Easing::Custom` pide un puntero a función.
pub fn ease_out(t: f32) -> f32 {
    cubic_bezier(0.215, 0.61, 0.355, 1.0, t)
}

/// Lo que se mueve con los tiempos de Javier: `cubic-bezier(0.22, 1, 0.36, 1)`, que sale rápido y se asienta largo.
pub fn sale(t: f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0, t)
}

/// Los colores con los tiempos de Javier: `ease` de CSS, `cubic-bezier(0.25, 0.1, 0.25, 1)`.
pub fn ease(t: f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0, t)
}

/// `cubic-bezier(.25, .46, .45, .94)`. Es una `fn` libre por lo mismo que `ease_out`.
// Sin uso aún: ningún consumidor en el plan 2.
#[allow(dead_code)]
pub fn ease_quad(t: f32) -> f32 {
    cubic_bezier(0.25, 0.46, 0.45, 0.94, t)
}

/// La curva de CSS con extremos (0, 0) y (1, 1) y puntos de control (x1, y1) y (x2, y2): busca el parámetro `s`
/// cuya x es `t` (Newton y, si no converge, bisección) y devuelve la y de ese `s`. Fuera de [0, 1] se satura.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    const EPS: f32 = 1e-6;
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // Cada coordenada es ((a·s + b)·s + c)·s, con c = 3·p1, b = 3·p2 − 6·p1 y a = 1 − 3·p2 + 3·p1.
    let coefficients =
        |p1: f32, p2: f32| (1.0 - 3.0 * p2 + 3.0 * p1, 3.0 * p2 - 6.0 * p1, 3.0 * p1);
    let (ax, bx, cx) = coefficients(x1, x2);
    let (ay, by, cy) = coefficients(y1, y2);
    let x = |s: f32| ((ax * s + bx) * s + cx) * s;
    let dx = |s: f32| (3.0 * ax * s + 2.0 * bx) * s + cx;
    let y = |s: f32| ((ay * s + by) * s + cy) * s;

    let mut s = t;
    for _ in 0..8 {
        let error = x(s) - t;
        if error.abs() < EPS {
            return y(s);
        }
        let slope = dx(s);
        if slope.abs() < EPS {
            break;
        }
        s -= error / slope;
        if !(0.0..=1.0).contains(&s) {
            break;
        }
    }

    // Respaldo: con x1 y x2 en [0, 1], x(s) crece, así que la bisección siempre encuentra el `s`.
    let (mut low, mut high) = (0.0, 1.0);
    s = t;
    for _ in 0..32 {
        let xs = x(s);
        if (xs - t).abs() < EPS {
            break;
        }
        if xs < t {
            low = s;
        } else {
            high = s;
        }
        s = (low + high) / 2.0;
    }
    y(s)
}

/// El nombre de la familia de la interfaz, el de la tabla `name` de `SPACE_MONO`.
pub const UI_FONT_NAME: &str = "Space Mono";
/// La fuente de la interfaz: fichas, marca, riel y pie.
pub const UI_FONT: Font = Font::with_name(UI_FONT_NAME);
/// El nombre de la familia de los títulos como la ve fontdb: la familia tipográfica (`name` 16) de `FRAUNCES` y de
/// `FRAUNCES_ITALIC`. La de `name` 1 es «Fraunces 72pt», pero fontdb prefiere la 16.
pub const DISPLAY_FONT_NAME: &str = "Fraunces";
/// La fuente de los títulos del panel del proyecto: el nombre (`--display` del boceto).
pub const DISPLAY_FONT: Font = Font::with_name(DISPLAY_FONT_NAME);
/// El lema de un proyecto: Fraunces en cursiva (`.lema` del boceto), la cara de `FRAUNCES_ITALIC`.
pub const LEMA_FONT: Font = Font {
    style: font::Style::Italic,
    ..DISPLAY_FONT
};
/// El nombre de la familia del texto corrido como la ve fontdb: la de `SPACE_GROTESK` y `SPACE_GROTESK_BOLD`.
pub const TEXT_FONT_NAME: &str = "Space Grotesk";
/// La fuente del texto corrido: Space Grotesk de peso 400.
pub const TEXT_FONT: Font = Font::with_name(TEXT_FONT_NAME);
/// Su negrita, de peso 600: la cara de `SPACE_GROTESK_BOLD`.
pub const TEXT_BOLD: Font = Font {
    weight: Weight::Semibold,
    ..TEXT_FONT
};
/// El tamaño del texto de la interfaz, en px lógicos.
pub const UI_SIZE: f32 = 11.5;
/// Grosor de los trazos de los íconos: el `+` y la × del encabezado, y los del riel y el pie.
pub const ICON_W: f32 = 1.25;
/// Space Mono Regular (OFL 1.1, `assets/fonts/OFL.txt`), de google/fonts `ofl/spacemono`.
pub static SPACE_MONO: &[u8] = include_bytes!("../assets/fonts/SpaceMono-Regular.ttf");
/// Fraunces 72pt Regular e Italic (OFL 1.1, `assets/fonts/OFL-Fraunces.txt`): instancias fijas de las variables
/// `Fraunces[SOFT,WONK,opsz,wght].ttf` y `Fraunces-Italic[SOFT,WONK,opsz,wght].ttf` de github.com/google/fonts,
/// `ofl/fraunces`, hechas con fontTools `varLib.instancer`:
///
/// ```text
/// uv run --with fonttools fonttools varLib.instancer "Fraunces[SOFT,WONK,opsz,wght].ttf" opsz=72 wght=400 SOFT=drop WONK=drop --update-name-table -o Fraunces72pt-Regular.ttf
/// uv run --with fonttools fonttools varLib.instancer "Fraunces-Italic[SOFT,WONK,opsz,wght].ttf" opsz=72 wght=400 SOFT=drop WONK=drop --update-name-table -o Fraunces72pt-Italic.ttf
/// ```
///
/// Las variables no sirven tal cual: su instancia por omisión es Black (`wght` 900), fontdb las ve como caras de peso
/// 900 y cosmic-text, al pedir 400, solo toma caras de ese peso exacto y deja el texto en la de respaldo.
pub static FRAUNCES: &[u8] = include_bytes!("../assets/fonts/Fraunces72pt-Regular.ttf");
pub static FRAUNCES_ITALIC: &[u8] = include_bytes!("../assets/fonts/Fraunces72pt-Italic.ttf");
/// Space Grotesk 400 y 600 (OFL 1.1, `assets/fonts/OFL-SpaceGrotesk.txt`): instancias fijas de la variable
/// `SpaceGrotesk[wght].ttf` de github.com/google/fonts, `ofl/spacegrotesk`, en el commit
/// `00a38a53f92aef923b9353f40128e8f4552ddae4` (sha256
/// `acad6de1fc93436f5c0f1f4137751ef04f1aea3063e7036535970ffcfbd79f72`), hechas con fontTools:
///
/// ```text
/// uv run --with fonttools fonttools varLib.instancer "SpaceGrotesk[wght].ttf" wght=400 --no-recalc-timestamp --update-name-table -o SpaceGrotesk-Regular.ttf
/// uv run --with fonttools fonttools varLib.instancer "SpaceGrotesk[wght].ttf" wght=600 --no-recalc-timestamp -o semi.ttf
/// uv run --with fonttools python -c 'from fontTools.ttLib import TTFont; f = TTFont("semi.ttf", recalcTimestamp=False); [setattr(n, "string", n.toUnicode().replace("Light", "SemiBold")) for n in f["name"].names]; f.save("SpaceGrotesk-SemiBold.ttf")'
/// ```
///
/// La variable no nombra el peso 600, así que `--update-name-table` falla con él: el tercer comando cambia «Light», el
/// nombre de su instancia por omisión (`wght` 300), por «SemiBold». La variable no sirve tal cual por lo mismo que la
/// de Fraunces.
pub static SPACE_GROTESK: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Regular.ttf");
pub static SPACE_GROTESK_BOLD: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-SemiBold.ttf");

/// La familia del kanji: la mincho del sistema, como el `--jp` del boceto. Si no está, cosmic-text toma la CJK de su
/// lista de respaldo (gótica, no mincho) y, si no hay ninguna, el kanji no se ve.
#[cfg(target_os = "macos")]
const GHOST_FAMILY: &str = "Hiragino Mincho ProN";
#[cfg(not(target_os = "macos"))]
const GHOST_FAMILY: &str = "Noto Serif CJK JP";
/// cosmic-text solo usa la familia pedida si alguna cara tiene el peso exacto. La Hiragino Mincho regular (W3) pesa
/// 300; es la que el navegador del boceto toma para el 400 de su CSS.
#[cfg(target_os = "macos")]
const GHOST_WEIGHT: Weight = Weight::Light;
#[cfg(not(target_os = "macos"))]
const GHOST_WEIGHT: Weight = Weight::Normal;
/// La mincho de los kanji grandes: las caras, los ajustes y la capa de GitHub.
pub const GHOST_FONT: Font = Font {
    weight: GHOST_WEIGHT,
    ..Font::with_name(GHOST_FAMILY)
};

#[cfg(test)]
pub(crate) mod tests {
    use cosmic_text::{Attrs, Buffer, Family, Metrics, Shaping};
    use iced::Size;

    use super::*;
    use crate::tema::tests::tema as tema_de;

    /// Vuelve a hueso al soltarse: con `--test-threads=1` todas las pruebas corren en el mismo hilo.
    pub(crate) struct Hueso;

    impl Drop for Hueso {
        fn drop(&mut self) {
            poner_tema(Tema::hueso());
        }
    }

    /// Pone `t` mientras viva lo que devuelve.
    #[must_use]
    pub(crate) fn poner(t: Tema) -> Hueso {
        poner_tema(t);
        Hueso
    }

    #[test]
    fn the_theme_is_per_thread() {
        let aztlan = tema_de("aztlan");
        let _hueso = poner(aztlan);
        assert_eq!(tema(), aztlan);
        assert_eq!(super::tinta(), aztlan.tinta);
        // Otro hilo sigue en hueso, y ponerle otro no toca el de este.
        std::thread::spawn(|| {
            assert_eq!(tema(), Tema::hueso());
            poner_tema(tema_de("timbre"));
            assert!(tema().claro);
        })
        .join()
        .expect("el otro hilo está en hueso");
        assert_eq!(tema(), aztlan);
    }

    #[test]
    fn the_functions_match_hueso() {
        for (nombre, color, hoy) in [
            ("tinta", super::tinta(), INK),
            ("tenue", tenue(), DIM),
            ("apagado", apagado(), MUTED),
            ("suave", suave(), SOFT_INK),
            ("negro", negro(), NEGRO),
            ("alzado", alzado(), ALZADO),
            ("linea_suave", linea_suave(), LINE_SOFT),
            ("linea", linea(), LINE),
            ("linea_fuerte", linea_fuerte(), LINE_STRONG),
            ("borde", borde(), BORDE),
            ("acento", acento(), RUST),
            ("oxido", oxido(), RUST),
            ("trabajando", trabajando(), RUST),
            ("trabajando_texto", trabajando_texto(), RUST),
            ("peligro", peligro(), RUST),
            ("ambar", ambar(), AMBER),
            ("verde", verde(), GREEN),
            ("palabra", palabra(), PALABRA_COLOR),
            ("aviso", aviso(), FONDO_AVISO),
            ("placa", placa(OPACIDAD), PLACA),
            ("capa", capa(), LAYER),
            ("filo", filo(), FILO),
            ("kanji", kanji(), KANJI),
            ("kanji_on", kanji_on(), KANJI_ON),
            ("kanji_tenue", kanji_tenue(), KANJI_TENUE),
            ("kanji_en_pastilla", kanji_en_pastilla(), KANJI_EN_PASTILLA),
            ("valor_en_pastilla", valor_en_pastilla(), VALOR_EN_PASTILLA),
            ("marca_en_pastilla", marca_en_pastilla(), MARCA_EN_PASTILLA),
        ] {
            assert_eq!(color, hoy, "{nombre}");
        }
    }

    /// Hueso con los cinco roles que ahí son óxido en cinco colores distintos: así se ve cuál lee cada uso.
    pub(crate) fn roles_distintos() -> Tema {
        Tema {
            acento: Color::from_rgb8(0xff, 0, 0),
            acento_texto: Color::from_rgb8(0, 0xff, 0),
            trabajando: Color::from_rgb8(0, 0, 0xff),
            trabajando_texto: Color::from_rgb8(0xff, 0xff, 0),
            peligro: Color::from_rgb8(0, 0xff, 0xff),
            ..Tema::hueso()
        }
    }

    #[test]
    fn each_function_reads_its_own_role() {
        let t = roles_distintos();
        let _hueso = poner(t);
        let roles = [
            (acento(), t.acento),
            (oxido(), t.acento_texto),
            (trabajando(), t.trabajando),
            (trabajando_texto(), t.trabajando_texto),
            (peligro(), t.peligro),
        ];
        for (i, (color, rol)) in roles.into_iter().enumerate() {
            assert_eq!(color, rol, "{i}");
        }
        assert_eq!(filo(), sobre(t.borde, t.borde.a, t.superficie));
        assert_eq!(kanji(), sobre(t.tinta, 0.62, t.superficie));
        assert_eq!(kanji_en_pastilla(), sobre(t.fondo, 0.8, t.tinta));
        assert_eq!(
            capa(),
            Color {
                a: 0.97,
                ..t.superficie
            }
        );
    }

    #[test]
    fn bezier_ends_and_is_monotonic() {
        for curva in [ease_out as fn(f32) -> f32, ease_quad, sale, ease] {
            assert_eq!(curva(0.0), 0.0);
            assert_eq!(curva(1.0), 1.0);
            let samples: Vec<f32> = (0..=100).map(|i| curva(i as f32 / 100.0)).collect();
            for pair in samples.windows(2) {
                assert!(pair[1] > pair[0], "no crece: {pair:?}");
            }
        }
    }

    #[test]
    fn bezier_known_value() {
        // `ease_out` es la ease-out cúbica de CSS: a la mitad vale lo que 1 − (1 − t)³, 0.875.
        let y = ease_out(0.5);
        assert!((y - 0.875).abs() <= 0.002, "ease_out(0.5) = {y}");
        // `ease_quad` a la mitad, resuelto aparte por bisección sobre la curva: 0.7713.
        let y = ease_quad(0.5);
        assert!((y - 0.7713).abs() <= 0.002, "ease_quad(0.5) = {y}");
        // `sale` y `ease` a la mitad, resueltas aparte por bisección sobre su curva: 0.9614 y 0.8024.
        let y = sale(0.5);
        assert!((y - 0.9614).abs() <= 0.002, "sale(0.5) = {y}");
        let y = ease(0.5);
        assert!((y - 0.8024).abs() <= 0.002, "ease(0.5) = {y}");
    }

    #[test]
    fn bezier_bisection_fallback() {
        // Con (1, 0) y (0, 1), x(s) = ((2s − 1)³ + 1) / 2: su derivada se anula en s = 0.5. Desde s = 0.49 el
        // primer paso de Newton (error ≈ 0.01, pendiente 0.0012) cae en s ≈ −7.8, fuera de [0, 1], y la respuesta
        // sale de la bisección. La referencia, en f64 y cerrada: s = (1 − ∛(1 − 2t)) / 2 e y(s) = s²(3 − 2s).
        let t = 0.49_f64;
        let s = (1.0 - (1.0 - 2.0 * t).cbrt()) / 2.0;
        let expected = s * s * (3.0 - 2.0 * s);
        let y = f64::from(cubic_bezier(1.0, 0.0, 0.0, 1.0, t as f32));
        assert!((y - expected).abs() <= 1e-3, "{y} en vez de {expected}");
    }

    #[test]
    fn ghost_font_has_the_kanji() {
        // Mismas fuentes del sistema que iced (`FontSystem::new`). Si la mincho no está, se avisa y no falla.
        let mut guard = crate::font::FONTS.lock().unwrap();
        let fonts = &mut guard.system;
        let installed = fonts
            .db()
            .faces()
            .any(|face| face.families.iter().any(|(f, _)| f == GHOST_FAMILY));
        if !installed {
            eprintln!("aviso: falta «{GHOST_FAMILY}»; los kanji salen con otra CJK o no salen");
            return;
        }
        let mut buffer = Buffer::new(fonts, Metrics::new(360.0, 360.0));
        // El peso como lo traduce iced_graphics (`to_weight`).
        let weight = match GHOST_WEIGHT {
            Weight::Light => cosmic_text::Weight::LIGHT,
            _ => cosmic_text::Weight::NORMAL,
        };
        let attrs = Attrs::new()
            .family(Family::Name(GHOST_FAMILY))
            .weight(weight);
        buffer.set_text(fonts, "鍔", &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(fonts, false);
        let glyph = buffer
            .layout_runs()
            .next()
            .and_then(|run| run.glyphs.first().cloned())
            .expect("el kanji tiene glifo");
        let face = fonts.db().face(glyph.font_id).expect("la cara existe");
        assert!(
            face.families.iter().any(|(f, _)| f == GHOST_FAMILY),
            "salió de {:?}",
            face.families
        );
        assert_ne!(glyph.glyph_id, 0, "glifo vacío (.notdef)");
    }

    #[test]
    fn space_mono_family_name() {
        let face = ttf_parser::Face::parse(SPACE_MONO, 0).expect("Space Mono no se pudo leer");
        let family = face
            .names()
            .into_iter()
            .filter(|name| name.name_id == ttf_parser::name_id::FAMILY && name.is_unicode())
            .map(|name| utf16be(name.name))
            .next();
        assert_eq!(family.as_deref(), Some(UI_FONT_NAME));
    }

    #[test]
    fn fraunces_family_name_and_faces() {
        for (bytes, style) in [
            (FRAUNCES, cosmic_text::Style::Normal),
            (FRAUNCES_ITALIC, cosmic_text::Style::Italic),
        ] {
            // Así la ve fontdb: una cara por archivo, derecha o cursiva, de peso 400, con la familia tipográfica
            // (`name` 16, «Fraunces»), no la de `name` 1 («Fraunces 72pt»). Si fuera de otro peso, cosmic-text no la
            // tomaría para una `Font` de 400 (ver `FRAUNCES`).
            let mut db = cosmic_text::fontdb::Database::new();
            db.load_font_data(bytes.to_vec());
            let faces: Vec<_> = db
                .faces()
                .map(|f| (f.families[0].0.clone(), f.style, f.weight))
                .collect();
            assert_eq!(
                faces,
                [(
                    DISPLAY_FONT_NAME.to_owned(),
                    style,
                    cosmic_text::Weight::NORMAL
                )]
            );
            // Fija: sin ejes de variación.
            let raw = ttf_parser::RawFace::parse(bytes, 0).expect("Fraunces no se pudo leer");
            assert!(raw.table(ttf_parser::Tag::from_bytes(b"fvar")).is_none());
        }
    }

    #[test]
    fn space_grotesk_faces_resolve() {
        use iced::advanced::graphics::text::to_attributes;

        // Un sistema de fuentes solo con las incluidas: ninguna instalada en la máquina puede contestar por ellas, y
        // las de los demás textos están ahí para que una de respaldo se note.
        let mut db = cosmic_text::fontdb::Database::new();
        for bytes in [
            SPACE_MONO,
            FRAUNCES,
            FRAUNCES_ITALIC,
            SPACE_GROTESK,
            SPACE_GROTESK_BOLD,
        ] {
            db.load_font_data(bytes.to_vec());
        }
        let mut fonts = cosmic_text::FontSystem::new_with_locale_and_db("es".into(), db);
        for (font, bytes, weight) in [
            (TEXT_FONT, SPACE_GROTESK, cosmic_text::Weight::NORMAL),
            (TEXT_BOLD, SPACE_GROTESK_BOLD, cosmic_text::Weight::SEMIBOLD),
        ] {
            let mut buffer = Buffer::new(&mut fonts, Metrics::new(14.5, 24.0));
            let attrs = to_attributes(font);
            buffer.set_text(&mut fonts, "tsuba", &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut fonts, false);
            let ids: Vec<_> = buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter().map(|g| g.font_id))
                .collect();
            assert_eq!(ids.len(), 5, "{weight:?}");
            for id in ids {
                let face = fonts.db().face(id).expect("la cara existe");
                assert_eq!(
                    (face.families[0].0.as_str(), face.weight),
                    (TEXT_FONT_NAME, weight)
                );
                // El archivo es el incluido, byte por byte.
                let same = fonts.db().with_face_data(id, |data, _| data == bytes);
                assert_eq!(same, Some(true), "{weight:?}");
            }
        }
    }

    #[test]
    fn space_grotesk_covers_spanish() {
        for bytes in [SPACE_GROTESK, SPACE_GROTESK_BOLD] {
            let face = ttf_parser::Face::parse(bytes, 0).expect("Space Grotesk no se pudo leer");
            for c in "áéíóúñÁÉÍÓÚÑ¿¡«»…—".chars() {
                assert!(face.glyph_index(c).is_some(), "falta «{c}»");
            }
        }
    }

    /// Lo que deja la tinta de `texto` en `font` a `px`, dibujado por iced en `INK` sobre negro.
    #[derive(Debug)]
    struct Tinta {
        /// La caja de los px con algún canal de más de 60: x, y, ancho y alto.
        caja: (usize, usize, usize, usize),
        /// Cuánta tinta hay, en px llenos: la suma del rojo de cada px sobre el rojo de `INK`.
        cobertura: f32,
        pixels: Vec<u8>,
    }

    fn tinta(texto: &str, font: Font, px: f32) -> Tinta {
        use iced::widget::{container, text};

        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let (w, h) = (900usize, (2.0 * px) as usize + 40);
        let pixels = crate::header::tests::render(
            container(text(texto.to_owned()).font(font).size(px).color(INK))
                .padding(20)
                .into(),
            Size::new(w as f32, h as f32),
        );
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let mut cobertura = 0.0;
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = crate::header::tests::px(&pixels, w as f32, x as f32, y as f32);
                cobertura += f32::from(r) / (INK.r * 255.0);
                if r.max(g).max(b) > 60 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
        assert!(x1 > x0 && y1 > y0, "«{texto}» no dejó tinta");
        Tinta {
            caja: (x0, y0, x1 - x0, y1 - y0),
            cobertura,
            pixels,
        }
    }

    #[test]
    fn fraunces_is_drawn_and_is_not_space_mono() {
        let fraunces = tinta("tsuba", DISPLAY_FONT, 72.0);
        let mono = tinta("tsuba", UI_FONT, 72.0);
        eprintln!(
            "tsuba a 72: Fraunces {fraunces:?}; Space Mono {mono:?}",
            fraunces = fraunces.caja,
            mono = mono.caja
        );
        // Las dos dibujan, y no igual: Space Mono es monoespaciada y Fraunces no.
        assert!(
            fraunces.caja.2.abs_diff(mono.caja.2) > 10,
            "{:?} {:?}",
            fraunces.caja,
            mono.caja
        );
        // Lo que mide iced también es de letra proporcional: cinco «i» miden mucho menos que cinco «M»; en Space
        // Mono, lo mismo.
        let medir = |t: &str, f: Font| crate::font::ancho(t, f, 72.0);
        let (i, m) = (medir("iiiii", DISPLAY_FONT), medir("MMMMM", DISPLAY_FONT));
        let (mono_i, mono_m) = (medir("iiiii", UI_FONT), medir("MMMMM", UI_FONT));
        eprintln!("a 72: Fraunces iiiii {i}, MMMMM {m}; Space Mono iiiii {mono_i}, MMMMM {mono_m}");
        assert!(i < m * 0.5, "{i} {m}");
        assert!((mono_i - mono_m).abs() < 0.5, "{mono_i} {mono_m}");
        // Y lo que mide es lo que dibuja: la tinta cabe en el ancho medido, con lo que sobresale un glifo.
        let w = medir("tsuba", DISPLAY_FONT);
        eprintln!(
            "tsuba a 72 medido: Fraunces {w}, Space Mono {}",
            medir("tsuba", UI_FONT)
        );
        assert!(
            fraunces.caja.2 as f32 <= w + 4.0 && fraunces.caja.2 as f32 >= w * 0.8,
            "{w} {:?}",
            fraunces.caja
        );
    }

    /// La familia y el estilo de la cara que elige cosmic-text, en las fuentes de iced, para «tsuba» en `font`.
    fn cara(font: Font) -> (String, cosmic_text::Style) {
        use cosmic_text::{Buffer, Metrics};
        use iced::advanced::graphics::text::{font_system, to_attributes, to_shaping};

        crate::palette::tests::fraunces();
        let mut fonts = font_system().write().expect("las fuentes de iced");
        let system = fonts.raw();
        let mut buffer = Buffer::new(system, Metrics::new(72.0, 72.0));
        // Armado como lo arma un `text`, con el `Shaping` de iced por omisión.
        let forma = to_shaping(iced::advanced::text::Shaping::default(), "tsuba");
        buffer.set_text(system, "tsuba", &to_attributes(font), forma, None);
        buffer.shape_until_scroll(system, false);
        let id = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter())
            .next()
            .expect("hay glifos")
            .font_id;
        let face = system.db().face(id).expect("la cara existe");
        (face.families[0].0.clone(), face.style)
    }

    #[test]
    fn the_title_and_the_lema_are_drawn_in_fraunces() {
        // La cara que elige cosmic-text es Fraunces, no la de respaldo («System Font» en la Mac, otra en Linux): la
        // búsqueda por familia y peso es la misma de fontdb en las dos.
        let fraunces = DISPLAY_FONT_NAME.to_owned();
        assert_eq!(
            cara(DISPLAY_FONT),
            (fraunces.clone(), cosmic_text::Style::Normal)
        );
        assert_eq!(cara(LEMA_FONT), (fraunces, cosmic_text::Style::Italic));
        // Y lleva la tinta de una regular, cerca de la de Space Mono a su tamaño: ni un trazo de pelo ni un negro.
        let titulo = tinta("tsuba", DISPLAY_FONT, 72.0);
        let mono = tinta("tsuba", UI_FONT, 72.0);
        let ratio = titulo.cobertura / mono.cobertura;
        eprintln!(
            "cobertura de tsuba a 72: Fraunces {:.0}, Space Mono {:.0} ({ratio:.2})",
            titulo.cobertura, mono.cobertura
        );
        assert!(
            (0.6..=1.4).contains(&ratio),
            "Fraunces / Space Mono = {ratio}"
        );
    }

    #[test]
    fn the_lema_is_drawn_in_the_italic_face() {
        // La cursiva se dibuja distinta de la derecha.
        let lema = "la guarda entre la mano y la hoja";
        let cursiva = tinta(lema, LEMA_FONT, 18.0);
        let derecha = tinta(lema, DISPLAY_FONT, 18.0);
        eprintln!(
            "lema a 18: cursiva {:?} {:.0}, derecha {:?} {:.0}",
            cursiva.caja, cursiva.cobertura, derecha.caja, derecha.cobertura
        );
        assert_ne!(cursiva.pixels, derecha.pixels);
        assert_ne!(cursiva.caja.2, derecha.caja.2);
    }

    /// Los nombres Unicode de la tabla `name` van en UTF-16BE. `Name::to_string` pide la feature `std` de
    /// ttf-parser, que aquí está apagada.
    fn utf16be(bytes: &[u8]) -> String {
        let units = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }

    #[test]
    fn colors_match_the_spec() {
        // Cada color contra la tabla del spec 6.1: los tres bytes y el alfa.
        let ink = [0xcd, 0xc4, 0xba];
        let cases: [(&str, Color, [u8; 3], f32); 11] = [
            ("PLACA", PLACA, [22, 18, 17], 0.86),
            ("BORDE", BORDE, [214, 192, 176], 0.36),
            ("INK", INK, ink, 1.0),
            ("RUST", RUST, [0xce, 0x5e, 0x32], 1.0),
            ("AMBER", AMBER, [0xc9, 0xa4, 0x5c], 1.0),
            ("GREEN", GREEN, [0x8c, 0x9a, 0x6e], 1.0),
            ("DIM", DIM, [0x80, 0x7a, 0x73], 1.0),
            ("LINE_SOFT", LINE_SOFT, ink, 0.13),
            ("LINE_STRONG", LINE_STRONG, ink, 0.42),
            // Los dos tonos de la ventana.
            ("marco", marco(0.86), [35, 30, 29], 0.86),
            ("terminal", terminal(0.86), [0, 0, 0], 0.86),
        ];
        for (name, color, rgb, alpha) in cases {
            let [r, g, b, _] = color.into_rgba8();
            assert_eq!([r, g, b], rgb, "{name}");
            assert!(
                (color.a - alpha).abs() < 1e-6,
                "{name}: alfa {} en vez de {alpha}",
                color.a
            );
        }
    }

    #[test]
    fn kanji_is_ink_over_the_plate() {
        // `INK` (205, 196, 186) sobre (22, 18, 17) al 62 % y al 92 %, calculado aparte y redondeado.
        assert_eq!(KANJI.into_rgba8(), [135, 128, 122, 255]);
        assert_eq!(KANJI_ON.into_rgba8(), [190, 182, 172, 255]);
        assert_eq!(KANJI_TENUE.into_rgba8(), [30, 26, 25, 255]);
        assert_eq!(ALZADO.into_rgba8(), [0x16, 0x12, 0x11, 255]);
        // El negro sobre la pastilla `INK` al 80, 65 y 45 %: la tinta al 20, 35 y 55 %, redondeada.
        assert_eq!(KANJI_EN_PASTILLA.into_rgba8(), [41, 39, 37, 255]);
        assert_eq!(VALOR_EN_PASTILLA.into_rgba8(), [72, 69, 65, 255]);
        assert_eq!(MARCA_EN_PASTILLA.into_rgba8(), [113, 108, 102, 255]);
        // `BORDE` (214, 192, 176) al 36 % sobre `ALZADO` (22, 18, 17), redondeado.
        assert_eq!(FILO.into_rgba8(), [91, 81, 74, 255]);
    }

    #[test]
    fn placa_takes_the_alpha() {
        let p = placa(0.6);
        assert_eq!(p.a, 0.6);
        assert_eq!(Color { a: PLACA.a, ..p }, PLACA, "mismo RGB que `PLACA`");
    }

    #[test]
    fn fade_scales_only_alpha() {
        assert_eq!(
            fade(INK, 0.5),
            Color {
                a: INK.a * 0.5,
                ..INK
            }
        );
        assert_eq!(fade(LINE_STRONG, 0.5).a, LINE_STRONG.a * 0.5);
        // Fuera de [0, 1] se acota: nunca más que el color ni menos que nada.
        assert_eq!(fade(LINE_STRONG, 2.0).a, LINE_STRONG.a);
        assert_eq!(fade(INK, -1.0).a, 0.0);
        assert_eq!(fade(INK, 0.0), Color { a: 0.0, ..INK });
    }

    #[test]
    fn timings_match_the_spec() {
        assert_eq!(SNAP, Duration::from_millis(90));
        assert_eq!(MOVE, Duration::from_millis(170));
        assert_eq!(SWAP, Duration::from_millis(210));
        assert_eq!(RAPIDO, Duration::from_millis(120));
        assert_eq!(MEDIO, Duration::from_millis(180));
        assert_eq!(LENTO, Duration::from_millis(220));
    }
}
