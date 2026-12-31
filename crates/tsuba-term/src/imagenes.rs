//! Las imágenes del protocolo de kitty (`ESC _ G … ESC \`). libghostty-vt hace casi todo: lee la secuencia,
//! descomprime, guarda las imágenes y dice dónde cae cada colocación en la vista. Aquí
//! va lo que le falta: el decodificador de PNG (la biblioteca no trae uno), encender el protocolo en cada terminal y
//! leer las colocaciones visibles con sus píxeles en RGBA8, listas para la GPU.
//!
//! Los píxeles viajan en el `Frame` solo la primera vez que la app ve una imagen (`Imagen::rgba`): después va la
//! generación sola y la app reusa los que ya tiene. Así mover la vista con una imagen en pantalla no vuelve a mandar
//! megabytes por el socket de `tsuba-sesion` en cada cuadro.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Once, OnceLock};

use serde::{Deserialize, Serialize};

use crate::ffi;

/// Lo más que guarda cada pantalla de un panel, en bytes. Ghostty pone 320 MB por omisión; un panel de Tsuba es uno de
/// muchos, y una imagen de 4K en RGBA ya son 33 MB.
const LIMITE_GUARDADO: u64 = 128 << 20;

/// Lo más que mide una imagen al salir del hilo del panel, en bytes de RGBA. Un mensaje de `tsuba-sesion` no pasa de
/// 16 MiB: una más grande se achica (como en pantalla nunca se ve más grande que el panel, casi nunca se nota).
pub(crate) const LIMITE_IMAGEN: usize = 12 << 20;

/// Una imagen de kitty. `generacion` la identifica: libghostty la cambia en cada transmisión, también si se reemplaza
/// una con el mismo id, y nunca la repite entre terminales.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imagen {
    pub generacion: u64,
    pub ancho: u32,
    pub alto: u32,
    /// RGBA8 sin premultiplicar, fila por fila, en sRGB. `None`: ya se mandó en un cuadro anterior y la app la tiene.
    pub rgba: Option<Arc<[u8]>>,
}

/// Dónde se dibuja una imagen, en la vista del panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colocacion {
    pub imagen: Arc<Imagen>,
    /// La celda de la esquina de arriba a la izquierda. La fila puede ser negativa: la imagen se fue subiendo y solo
    /// se ve su parte de abajo.
    pub col: i32,
    pub fila: i32,
    /// Lo que mide en pantalla, en px físicos.
    pub ancho_px: u32,
    pub alto_px: u32,
    /// El pedazo de la imagen que se dibuja: x, y, ancho y alto en sus píxeles.
    pub fuente: [u32; 4],
    /// Negativa: debajo del texto. Cero o más: encima.
    pub z: i32,
}

/// Una colocación sin los píxeles: la generación, la celda, el tamaño, el pedazo y la z.
type Llave = (u64, i32, i32, u32, u32, [u32; 4], i32);

impl Colocacion {
    /// La misma colocación sin los píxeles: lo que se compara para saber si algo se movió.
    fn llave(&self) -> Llave {
        (
            self.imagen.generacion,
            self.col,
            self.fila,
            self.ancho_px,
            self.alto_px,
            self.fuente,
            self.z,
        )
    }
}

/// Si la biblioteca se compiló con las imágenes de kitty. Sin ellas todo sigue igual, sin imágenes.
pub(crate) fn compiladas() -> bool {
    static SI: OnceLock<bool> = OnceLock::new();
    *SI.get_or_init(|| {
        let mut si = false;
        let r = unsafe {
            ffi::ghostty_build_info(ffi::GHOSTTY_BUILD_INFO_KITTY_GRAPHICS, (&raw mut si).cast())
        };
        r == ffi::GHOSTTY_SUCCESS && si
    })
}

/// Pone el decodificador de PNG, una vez por proceso: es global en la biblioteca.
fn instalar_png() {
    static UNA: Once = Once::new();
    UNA.call_once(|| {
        let f: ffi::GhosttySysDecodePngFn = decodificar_png;
        let r =
            unsafe { ffi::ghostty_sys_set(ffi::GHOSTTY_SYS_OPT_DECODE_PNG, f as *const c_void) };
        debug_assert_eq!(r, ffi::GHOSTTY_SUCCESS);
    });
}

/// El PNG en RGBA8, en memoria del asignador que pasa la biblioteca: ella la suelta. Uno que no se puede leer, o que
/// no cabe en lo que deja el asignador, se rechaza.
unsafe extern "C" fn decodificar_png(
    _: *mut c_void,
    asignador: ffi::GhosttyAllocatorRef,
    data: *const u8,
    len: usize,
    out: *mut ffi::GhosttySysImage,
) -> bool {
    if data.is_null() || out.is_null() {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    // Un pánico no puede cruzar a C.
    let Ok(Ok(imagen)) = std::panic::catch_unwind(|| {
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
    }) else {
        return false;
    };
    let rgba = imagen.into_rgba8();
    let (ancho, alto) = rgba.dimensions();
    let pixeles = rgba.into_raw();
    let destino = unsafe { ffi::ghostty_alloc(asignador, pixeles.len()) };
    if destino.is_null() {
        return false;
    }
    unsafe {
        ptr::copy_nonoverlapping(pixeles.as_ptr(), destino, pixeles.len());
        out.write(ffi::GhosttySysImage {
            width: ancho,
            height: alto,
            data: destino,
            data_len: pixeles.len(),
        });
    }
    true
}

/// Enciende el protocolo en `terminal`, solo con las imágenes que llegan en la propia secuencia (`t=d`). Devuelve si
/// quedó encendido.
///
/// Por ruta (archivo, temporal o memoria compartida) no se lee nada, a diferencia de kitty y Ghostty: quien escribe en
/// el panel puede ser un servidor al otro lado de un `ssh`, y la respuesta le diría qué archivos hay en esta
/// computadora y cuánto miden. Los temporales, además, se borran al leerse. Se apagan aquí aunque la biblioteca ya los
/// traiga apagados: que no dependa de su valor de fábrica.
pub(crate) fn encender(terminal: ffi::GhosttyTerminal) -> bool {
    if !compiladas() {
        return false;
    }
    instalar_png();
    let limite = LIMITE_GUARDADO;
    let no = false;
    // Primero los medios: si uno no se pudo apagar, el protocolo no se enciende.
    let opciones: [(i32, *const c_void); 4] = [
        (
            ffi::GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_FILE,
            (&raw const no).cast(),
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_TEMP_FILE,
            ptr::null(),
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_SHARED_MEM,
            (&raw const no).cast(),
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT,
            (&raw const limite).cast(),
        ),
    ];
    opciones.into_iter().all(|(opcion, valor)| unsafe {
        ffi::ghostty_terminal_set(terminal, opcion, valor) == ffi::GHOSTTY_SUCCESS
    })
}

/// Una colocación como la lee el hilo del panel, siempre con sus píxeles.
#[derive(Clone, Debug)]
pub(crate) struct Leida {
    pub generacion: u64,
    pub ancho: u32,
    pub alto: u32,
    pub rgba: Arc<[u8]>,
    pub col: i32,
    pub fila: i32,
    pub ancho_px: u32,
    pub alto_px: u32,
    pub fuente: [u32; 4],
    pub z: i32,
}

/// Lee las colocaciones visibles de `terminal`, en el orden de la biblioteca. Los píxeles de cada imagen se convierten
/// una sola vez (`cache`, por generación); al final `cache` se queda solo con los de lo que se ve.
///
/// # Safety
/// `terminal` y `iterador` son válidos, y nadie escribe al terminal mientras tanto.
pub(crate) unsafe fn leer(
    terminal: ffi::GhosttyTerminal,
    iterador: ffi::GhosttyKittyGraphicsPlacementIterator,
    cache: &mut HashMap<u64, (u32, u32, Arc<[u8]>)>,
) -> Vec<Leida> {
    let mut leidas = Vec::new();
    let mut graficos: ffi::GhosttyKittyGraphics = ptr::null_mut();
    let r = unsafe {
        ffi::ghostty_terminal_get(
            terminal,
            ffi::GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS,
            (&raw mut graficos).cast(),
        )
    };
    let mut generacion = 0u64;
    if r != ffi::GHOSTTY_SUCCESS
        || graficos.is_null()
        || unsafe {
            ffi::ghostty_kitty_graphics_get(
                graficos,
                ffi::GHOSTTY_KITTY_GRAPHICS_DATA_GENERATION,
                (&raw mut generacion).cast(),
            )
        } != ffi::GHOSTTY_SUCCESS
        || generacion == 0
    {
        cache.clear();
        return leidas;
    }
    let mut iterador = iterador;
    if unsafe {
        ffi::ghostty_kitty_graphics_get(
            graficos,
            ffi::GHOSTTY_KITTY_GRAPHICS_DATA_PLACEMENT_ITERATOR,
            (&raw mut iterador).cast(),
        )
    } != ffi::GHOSTTY_SUCCESS
    {
        return leidas;
    }
    let mut usadas = HashMap::new();
    while unsafe { ffi::ghostty_kitty_graphics_placement_next(iterador) } {
        let mut virtual_ = false;
        let mut id = 0u32;
        let mut z = 0i32;
        let ok = unsafe {
            ffi::ghostty_kitty_graphics_placement_get(
                iterador,
                ffi::GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_IS_VIRTUAL,
                (&raw mut virtual_).cast(),
            ) == ffi::GHOSTTY_SUCCESS
                && ffi::ghostty_kitty_graphics_placement_get(
                    iterador,
                    ffi::GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_IMAGE_ID,
                    (&raw mut id).cast(),
                ) == ffi::GHOSTTY_SUCCESS
                && ffi::ghostty_kitty_graphics_placement_get(
                    iterador,
                    ffi::GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_Z,
                    (&raw mut z).cast(),
                ) == ffi::GHOSTTY_SUCCESS
        };
        // Las virtuales (los marcadores Unicode) no tienen lugar propio en la vista.
        if !ok || virtual_ {
            continue;
        }
        let imagen = unsafe { ffi::ghostty_kitty_graphics_image(graficos, id) };
        if imagen.is_null() {
            continue;
        }
        let mut info = ffi::GhosttyKittyGraphicsPlacementRenderInfo {
            size: size_of::<ffi::GhosttyKittyGraphicsPlacementRenderInfo>(),
            ..Default::default()
        };
        let r = unsafe {
            ffi::ghostty_kitty_graphics_placement_render_info(iterador, imagen, terminal, &mut info)
        };
        if r != ffi::GHOSTTY_SUCCESS
            || !info.viewport_visible
            || info.pixel_width == 0
            || info.pixel_height == 0
        {
            continue;
        }
        let mut gen_imagen = 0u64;
        if unsafe {
            ffi::ghostty_kitty_graphics_image_get(
                imagen,
                ffi::GHOSTTY_KITTY_IMAGE_DATA_GENERATION,
                (&raw mut gen_imagen).cast(),
            )
        } != ffi::GHOSTTY_SUCCESS
        {
            continue;
        }
        let Some((ancho_orig, alto_orig, ancho, alto, rgba)) = (match cache.get(&gen_imagen) {
            Some((a, b, rgba)) => {
                unsafe { dimensiones(imagen) }.map(|(w, h)| (w, h, *a, *b, rgba.clone()))
            }
            None => unsafe { pixeles(imagen) }.map(|(w, h, a, b, rgba)| {
                cache.insert(gen_imagen, (a, b, rgba.clone()));
                (w, h, a, b, rgba)
            }),
        }) else {
            continue;
        };
        usadas.insert(gen_imagen, ());
        // Si se achicó al convertirla, el pedazo que se dibuja se achica igual.
        let escala =
            |v: u32, de: u32, a: u32| (u64::from(v) * u64::from(a) / u64::from(de.max(1))) as u32;
        leidas.push(Leida {
            generacion: gen_imagen,
            ancho,
            alto,
            rgba,
            col: info.viewport_col,
            fila: info.viewport_row,
            ancho_px: info.pixel_width,
            alto_px: info.pixel_height,
            fuente: [
                escala(info.source_x, ancho_orig, ancho),
                escala(info.source_y, alto_orig, alto),
                escala(info.source_width, ancho_orig, ancho),
                escala(info.source_height, alto_orig, alto),
            ],
            z,
        });
    }
    cache.retain(|g, _| usadas.contains_key(g));
    leidas
}

/// El ancho y alto originales de `imagen`.
unsafe fn dimensiones(imagen: ffi::GhosttyKittyGraphicsImage) -> Option<(u32, u32)> {
    let (mut ancho, mut alto) = (0u32, 0u32);
    let ok = unsafe {
        ffi::ghostty_kitty_graphics_image_get(
            imagen,
            ffi::GHOSTTY_KITTY_IMAGE_DATA_WIDTH,
            (&raw mut ancho).cast(),
        ) == ffi::GHOSTTY_SUCCESS
            && ffi::ghostty_kitty_graphics_image_get(
                imagen,
                ffi::GHOSTTY_KITTY_IMAGE_DATA_HEIGHT,
                (&raw mut alto).cast(),
            ) == ffi::GHOSTTY_SUCCESS
    };
    (ok && ancho > 0 && alto > 0).then_some((ancho, alto))
}

/// Los píxeles de `imagen` en RGBA8: el ancho y alto originales y los de lo convertido, que se achica si pasa de
/// `LIMITE_IMAGEN`. `None` si todavía no llegan (una transmisión en pedazos) o no cuadran con su formato.
#[allow(clippy::type_complexity)]
unsafe fn pixeles(
    imagen: ffi::GhosttyKittyGraphicsImage,
) -> Option<(u32, u32, u32, u32, Arc<[u8]>)> {
    let (ancho, alto) = unsafe { dimensiones(imagen) }?;
    let mut formato = 0i32;
    let mut datos: *const u8 = ptr::null();
    let mut largo = 0usize;
    let ok = unsafe {
        ffi::ghostty_kitty_graphics_image_get(
            imagen,
            ffi::GHOSTTY_KITTY_IMAGE_DATA_FORMAT,
            (&raw mut formato).cast(),
        ) == ffi::GHOSTTY_SUCCESS
            && ffi::ghostty_kitty_graphics_image_get(
                imagen,
                ffi::GHOSTTY_KITTY_IMAGE_DATA_DATA_PTR,
                (&raw mut datos).cast(),
            ) == ffi::GHOSTTY_SUCCESS
            && ffi::ghostty_kitty_graphics_image_get(
                imagen,
                ffi::GHOSTTY_KITTY_IMAGE_DATA_DATA_LEN,
                (&raw mut largo).cast(),
            ) == ffi::GHOSTTY_SUCCESS
    };
    if !ok || datos.is_null() {
        return None;
    }
    let datos = unsafe { std::slice::from_raw_parts(datos, largo) };
    let rgba = a_rgba(formato, ancho, alto, datos)?;
    let (a, b, rgba) = achicar(ancho, alto, rgba);
    Some((ancho, alto, a, b, rgba.into()))
}

/// `datos` en RGBA8; `None` si su largo no es el del formato.
pub(crate) fn a_rgba(formato: i32, ancho: u32, alto: u32, datos: &[u8]) -> Option<Vec<u8>> {
    let por_pixel = match formato {
        ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGBA => 4,
        ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGB => 3,
        ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA => 2,
        ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY => 1,
        _ => return None,
    };
    let n = (ancho as usize).checked_mul(alto as usize)?;
    if datos.len() != n.checked_mul(por_pixel)? {
        return None;
    }
    if por_pixel == 4 {
        return Some(datos.to_vec());
    }
    let mut rgba = Vec::with_capacity(n * 4);
    for p in datos.chunks_exact(por_pixel) {
        rgba.extend_from_slice(&match *p {
            [r, g, b] => [r, g, b, 255],
            [y, a] => [y, y, y, a],
            [y] => [y, y, y, 255],
            _ => unreachable!("chunks_exact de {por_pixel}"),
        });
    }
    Some(rgba)
}

/// La imagen tal cual si cabe en `LIMITE_IMAGEN`; si no, achicada a lo que cabe, con la misma proporción.
fn achicar(ancho: u32, alto: u32, rgba: Vec<u8>) -> (u32, u32, Vec<u8>) {
    if rgba.len() <= LIMITE_IMAGEN {
        return (ancho, alto, rgba);
    }
    let factor = (LIMITE_IMAGEN as f64 / rgba.len() as f64).sqrt();
    let a = ((f64::from(ancho) * factor) as u32).max(1);
    let b = ((f64::from(alto) * factor) as u32).max(1);
    let Some(original) = image::RgbaImage::from_raw(ancho, alto, rgba) else {
        return (1, 1, vec![0; 4]);
    };
    let chica = image::imageops::resize(&original, a, b, image::imageops::FilterType::Triangle);
    (a, b, chica.into_raw())
}

/// Lo que el hilo del panel recuerda de las imágenes entre cuadros.
#[derive(Default)]
pub(crate) struct Enviadas {
    /// Los píxeles ya convertidos, por generación: el ancho y alto de lo convertido y los bytes.
    pub cache: HashMap<u64, (u32, u32, Arc<[u8]>)>,
    /// Las generaciones cuyos píxeles ya tiene la app: las de la última lista mandada.
    pub en_la_app: HashMap<u64, ()>,
    /// Lo último mandado, sin píxeles, para no mandar otra vez lo mismo.
    pub ultimas: Vec<Llave>,
}

impl Enviadas {
    /// Las colocaciones para el siguiente cuadro, o `None` si son las mismas de antes y no es completo. Con `completo`
    /// (la app tiró lo que tenía) van todos los píxeles. Los de imágenes que la app no tiene van hasta llenar
    /// `presupuesto` bytes; si algo no cupo, el segundo valor es `true` y lo que falta sale en el siguiente cuadro.
    pub fn cuadro(
        &mut self,
        leidas: Vec<Leida>,
        completo: bool,
        presupuesto: usize,
    ) -> (Option<Vec<Colocacion>>, bool) {
        if completo {
            self.en_la_app.clear();
        }
        let mut gastado = 0usize;
        let mut falta = false;
        let mut lista = Vec::with_capacity(leidas.len());
        let mut tiene = HashMap::new();
        for l in leidas {
            let ya =
                self.en_la_app.contains_key(&l.generacion) || tiene.contains_key(&l.generacion);
            let rgba = if ya {
                None
            } else if gastado + l.rgba.len() <= presupuesto || gastado == 0 {
                gastado += l.rgba.len();
                Some(l.rgba)
            } else {
                // No cupo en este cuadro: sale en el siguiente.
                falta = true;
                continue;
            };
            tiene.insert(l.generacion, ());
            lista.push(Colocacion {
                imagen: Arc::new(Imagen {
                    generacion: l.generacion,
                    ancho: l.ancho,
                    alto: l.alto,
                    rgba,
                }),
                col: l.col,
                fila: l.fila,
                ancho_px: l.ancho_px,
                alto_px: l.alto_px,
                fuente: l.fuente,
                z: l.z,
            });
        }
        let llaves: Vec<_> = lista.iter().map(Colocacion::llave).collect();
        // `falta` cambia la lista aunque las llaves coincidan: se vuelve a leer en el siguiente cuadro.
        if !completo && !falta && llaves == self.ultimas {
            return (None, false);
        }
        self.ultimas = llaves;
        self.en_la_app = tiene;
        (Some(lista), falta)
    }
}

/// Junta en `nuevas` los píxeles que solo traían las `viejas`: dos cuadros juntados (`Frame::merge`) no pierden una
/// imagen que el primero traía y el segundo ya no manda.
pub(crate) fn heredar(viejas: &[Colocacion], nuevas: &mut [Colocacion]) {
    for n in nuevas.iter_mut().filter(|n| n.imagen.rgba.is_none()) {
        if let Some(v) = viejas
            .iter()
            .find(|v| v.imagen.generacion == n.imagen.generacion && v.imagen.rgba.is_some())
        {
            n.imagen = v.imagen.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_formatos_salen_en_rgba() {
        let rgba = |f, d: &[u8]| a_rgba(f, 1, 1, d);
        assert_eq!(
            rgba(ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGB, &[1, 2, 3]),
            Some(vec![1, 2, 3, 255])
        );
        assert_eq!(
            rgba(ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY, &[7]),
            Some(vec![7, 7, 7, 255])
        );
        assert_eq!(
            rgba(ffi::GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA, &[7, 9]),
            Some(vec![7, 7, 7, 9])
        );
        assert_eq!(
            rgba(ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGBA, &[1, 2, 3, 4]),
            Some(vec![1, 2, 3, 4])
        );
        // Un largo que no cuadra se rechaza.
        assert_eq!(rgba(ffi::GHOSTTY_KITTY_IMAGE_FORMAT_RGB, &[1, 2]), None);
    }

    #[test]
    fn una_imagen_enorme_se_achica_a_lo_que_cabe() {
        let lado = 2048u32;
        let (a, b, rgba) = achicar(lado, lado / 2, vec![9; (lado * lado / 2 * 4) as usize]);
        assert!(rgba.len() <= LIMITE_IMAGEN, "{}", rgba.len());
        assert_eq!(rgba.len(), (a * b * 4) as usize);
        assert!(a.abs_diff(b * 2) <= 2, "la proporción: {a}×{b}");
    }

    fn leida(generacion: u64, fila: i32, bytes: usize) -> Leida {
        Leida {
            generacion,
            ancho: 1,
            alto: 1,
            rgba: vec![0; bytes].into(),
            col: 0,
            fila,
            ancho_px: 10,
            alto_px: 10,
            fuente: [0, 0, 1, 1],
            z: 0,
        }
    }

    #[test]
    fn los_pixeles_van_una_vez() {
        let mut e = Enviadas::default();
        let (lista, falta) = e.cuadro(vec![leida(5, 0, 4)], false, 100);
        assert!(!falta);
        assert!(lista.unwrap()[0].imagen.rgba.is_some());
        // Lo mismo otra vez: nada.
        assert_eq!(e.cuadro(vec![leida(5, 0, 4)], false, 100).0, None);
        // Se movió: va otra vez, sin píxeles.
        let lista = e.cuadro(vec![leida(5, -1, 4)], false, 100).0.unwrap();
        assert_eq!(lista[0].fila, -1);
        assert!(lista[0].imagen.rgba.is_none());
        // Un cuadro completo los vuelve a mandar.
        let lista = e.cuadro(vec![leida(5, -1, 4)], true, 100).0.unwrap();
        assert!(lista[0].imagen.rgba.is_some());
        // Se fue y volvió: la app la soltó, va con píxeles.
        assert_eq!(e.cuadro(vec![], false, 100).0, Some(vec![]));
        assert!(
            e.cuadro(vec![leida(5, 0, 4)], false, 100).0.unwrap()[0]
                .imagen
                .rgba
                .is_some()
        );
    }

    #[test]
    fn lo_que_no_cabe_sale_despues() {
        let mut e = Enviadas::default();
        let (lista, falta) = e.cuadro(vec![leida(1, 0, 60), leida(2, 5, 60)], false, 100);
        assert!(falta);
        assert_eq!(lista.unwrap().len(), 1);
        let (lista, falta) = e.cuadro(vec![leida(1, 0, 60), leida(2, 5, 60)], false, 100);
        assert!(!falta);
        let lista = lista.unwrap();
        assert!(lista[0].imagen.rgba.is_none() && lista[1].imagen.rgba.is_some());
    }

    #[test]
    fn juntar_cuadros_no_pierde_pixeles() {
        let mut e = Enviadas::default();
        let primero = e.cuadro(vec![leida(3, 0, 4)], false, 100).0.unwrap();
        let mut segundo = e.cuadro(vec![leida(3, 1, 4)], false, 100).0.unwrap();
        heredar(&primero, &mut segundo);
        assert_eq!(segundo[0].fila, 1);
        assert!(segundo[0].imagen.rgba.is_some());
    }
}
