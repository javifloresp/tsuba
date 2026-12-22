//! El cajón de proyectos (spec de sesiones §4.5, boceto `agente-salir-cajon-v2.html`, parte 03): una hoja junto al
//! riel, como la columna de ajustes, que cambia de proyecto, abre worktrees y crea uno nuevo. Arriba el buscador «Ir a
//! proyecto o worktree» con su atajo; luego «01 ABIERTOS» (cada proyecto con su cara chica, su nombre y su estado y,
//! debajo, con sangría, sus worktrees y «+ nuevo worktree»; al final, «Sueltas», con cuántas pestañas tiene) y
//! «02 TODOS» (los de la lista que no están abiertos, con cuándo se usaron), y al final «+ abrir carpeta…». ↑ y ↓ eligen, Enter o un clic hacen lo
//! del renglón, y Esc lo cierra. Lo abren ⌘P, el líder y `p`, «Worktrees del proyecto» (con el activo arriba) y el
//! conteo «+N» del riel. Sin grabado: el cajón es para moverse rápido.
//!
//! Lo que lee el disco o corre git va en hilos: al abrir, uno lee los worktrees de los abiertos y cuáles de la lista ya
//! no están en el disco (`leer`) y lo entrega (`Message::WorktreesListos`); luego cuenta los cambios de cada worktree,
//! pocos a la vez (`contar`), y lo vuelve a entregar con el mismo pedido. El worktree nuevo se crea en otro hilo
//! (`creado`). `filas` es puro: arma los renglones con lo que ya se leyó.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use iced::keyboard::key::Named;
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::text::{IntoFragment, LineHeight, Text, Wrapping};
use iced::widget::{column, container, opaque, operation, pin, row, space, text, text_input};
use iced::{Background, Border, Center, Color, Element, Fill, Font, Padding, Point, Task};
use tsuba_plugin::RunState;

use crate::app::{App, Message};
use crate::bindings::{Action, Os};
use crate::caras::{self, Tramada};
use crate::chrome::Chrome;
use crate::dossier::raya;
use crate::finder::plain;
use crate::frame::contains;
use crate::grid::PaneId;
use crate::header::{cells, cortar, text_width, urgent};
use crate::idioma::t;
use crate::input::shortcut;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, UI_FONT, UI_SIZE, fade};
use crate::notice::CONFIRM_WINDOW;
use crate::panel_proyecto::cambios;
use crate::panel_vista::cambios_texto;
use crate::preview::grid_font;
use crate::proyecto::{ProyectoId, Worktree, crear_worktree, worktrees};
use crate::rail::{CaraRiel, cara_de, caras_del_riel};
use crate::tab_life::ubicada;
use crate::tabs::Tab;
use crate::tocable::{self, ENCOGE_RENGLON, Estilo, Tocable};

/// El `text_input` de buscar y el de la rama de «+ nuevo worktree».
pub const CAMPO: &str = "tsuba.cajon";
pub const RAMA: &str = "tsuba.cajon.rama";
/// El ancho del cajón (`.cajon`, D5).
pub const W: f32 = 330.0;
/// Del borde del riel a la hoja, y del encabezado a la hoja (`.cajon`).
const DESDE_RIEL: f32 = 10.0;
const BAJO_ENCABEZADO: f32 = 8.0;
/// Los márgenes de la hoja (`.cajon`): 18 arriba y a los lados, 14 abajo.
const PAD_TOP: f32 = 18.0;
const PAD_X: f32 = 18.0;
const PAD_BOTTOM: f32 = 14.0;
/// El buscador (`.buscar`): su alto, el margen de su texto, sus esquinas y su letra. Su atajo (`.buscar kbd`): su
/// letra, su margen y sus esquinas.
const FIELD_H: f32 = 36.0;
const FIELD_PAD: f32 = 12.0;
const FIELD_RADIUS: f32 = 8.0;
const FIELD_SIZE: f32 = 12.5;
const KBD_SIZE: f32 = 10.5;
const KBD_PAD: [f32; 2] = [3.0, 6.0];
const KBD_RADIUS: f32 = 4.0;
/// El título de un grupo (`.grupo`): 16 px arriba, 6 abajo y 4 a los lados de una letra de 10.5 en su renglón de 11.
const GRUPO_TOP: f32 = 16.0;
const GRUPO_BOTTOM: f32 = 6.0;
const GRUPO_X: f32 = 4.0;
const GRUPO_SIZE: f32 = 10.5;
const GRUPO_LETRA_H: f32 = 11.0;
const GRUPO_H: f32 = GRUPO_TOP + GRUPO_LETRA_H + GRUPO_BOTTOM;
/// El renglón de un proyecto (`.op`): su alto, su margen a los lados, sus esquinas y su letra; la columna de la cara
/// (D6) y la de la marca «//», y lo que va entre sus piezas.
const OP_H: f32 = 34.0;
const OP_PAD: f32 = 10.0;
const OP_RADIUS: f32 = 6.0;
const OP_SIZE: f32 = 13.0;
const CARA: f32 = 22.0;
const MARCA_W: f32 = 16.0;
const GAP: f32 = 10.0;
/// El ancho de la × que quita un proyecto de la lista, donde se puede apretar.
const EQUIS_W: f32 = 16.0;
/// El valor de la derecha (`.op .v`) y el punto de «trabajando» (`.op .pt`), con su hueco.
const VALOR_SIZE: f32 = 10.5;
const PUNTO: f32 = 6.0;
const PUNTO_GAP: f32 = 6.0;
/// El renglón de un worktree (`.wt`): su alto, dónde empieza su texto, su letra (la de la terminal) y lo menos que
/// mide su línea. El de «+ nuevo worktree» (`.wt.mas`): su alto y su letra.
const WT_H: f32 = 26.0;
const WT_X: f32 = 42.0;
const WT_SIZE: f32 = 12.0;
const WT_LINEA_MIN: f32 = 12.0;
const MAS_H: f32 = 24.0;
const MAS_SIZE: f32 = 11.0;
/// La línea de un worktree sobre la pastilla hueso: el negro, con el alfa de `look::linea_suave`.
fn linea_en_pastilla() -> Color {
    Color {
        a: 0.13,
        ..look::negro()
    }
}
const MARCA: &str = "//";
const PLACEHOLDER: &str = "Ir a proyecto o worktree";
/// El mismo, con las pestañas de cada proyecto (`Cajon::pestanas`).
const PLACEHOLDER_PESTANAS: &str = "Ir a proyecto o pestaña";
/// Lo que dice el buscador en modo vista.
const PLACEHOLDER_VISTA: &str = "i para buscar";
const NUEVO: &str = "+ nuevo worktree";
const ABRIR: &str = "+ abrir carpeta…";
/// La × de un proyecto de «Todos», y lo que dice su renglón entre la primera vez y la segunda.
const EQUIS: &str = "×";
const QUITAR: &str = "¿quitar?";
const RAMA_PLACEHOLDER: &str = "Rama";
const NOTHING: &str = "nada coincide";
const CARGANDO: &str = "…";
const AQUI: &str = "aquí";
/// Cuántos `git status` corren a la vez al contar los cambios de los worktrees (`contar`).
const A_LA_VEZ: usize = 4;

/// Un renglón del cajón, por grupo: «Abiertos» (cada proyecto con sus worktrees y «+ nuevo worktree», y al final
/// «Sueltas») y «Todos».
#[derive(Clone, Debug, PartialEq)]
pub enum Fila {
    /// Un proyecto con pestañas, con los worktrees que se ven bajo él (vacío mientras se leen).
    Abierto {
        id: ProyectoId,
        worktrees: Vec<Worktree>,
    },
    NuevoWorktree(ProyectoId),
    /// Una pestaña del proyecto de arriba, por su `Tab::serie` (`Cajon::pestanas`).
    Pestana(u64),
    /// Uno de la lista sin pestañas: cuándo se usó y si sigue en el disco (mientras no se sabe, sí).
    Todo {
        id: ProyectoId,
        hace: String,
        existe: bool,
    },
    /// «Sueltas», un proyecto más al final de Abiertos (D4), con cuántas pestañas sueltas hay.
    Sueltas(usize),
    /// Elige una carpeta con el selector de la Mac y abre ahí una pestaña: así entra un proyecto que la lista no conoce.
    AbrirCarpeta,
}

/// Lo que lee el hilo del cajón al abrirse (`leer`): los worktrees de cada proyecto abierto, los de la lista que ya no
/// están en el disco y cuántos cambios tiene cada worktree, por su carpeta (sin los que git no pudo contar).
#[derive(Clone, Debug, Default)]
pub struct Leidos {
    pub worktrees: HashMap<ProyectoId, Vec<Worktree>>,
    pub faltan: HashSet<ProyectoId>,
    pub cambios: HashMap<PathBuf, u32>,
}

/// Lo que busca el cajón, el renglón elegido y lo que se leyó al abrirlo. Se queda al cerrarlo, para dibujarlo mientras
/// se funde.
#[derive(Default)]
pub struct Cajon {
    pub buscar: String,
    /// El renglón elegido, en `renglones`.
    pub chosen: usize,
    /// El proyecto que va primero en «Abiertos»: el activo, con «Worktrees del proyecto».
    pub arriba: Option<ProyectoId>,
    /// `None` mientras el hilo lee.
    pub leidos: Option<Leidos>,
    /// El número del último pedido al hilo: lo que vuelva de uno anterior se descarta.
    pub(crate) pedido: u64,
    /// El «+ nuevo worktree» que se volvió el campo «Rama»: su proyecto y lo escrito.
    pub rama: Option<(ProyectoId, String)>,
    /// El proyecto de «Todos» que se pidió quitar de la lista: la segunda vez se quita.
    pub quitar: Option<ProyectoId>,
    /// El modo vista (`[cajon] vim`): las letras mueven, como en vim, y no escriben (`App::cajon_vim_key`).
    pub vista: bool,
    /// Bajo cada proyecto abierto van sus pestañas (`[cajon] pestanas`), y no sus worktrees.
    pub pestanas: bool,
}

/// Un renglón que se elige: su fila en `filas` y, si es uno de sus worktrees, cuál.
pub(crate) type Renglon = (usize, Option<usize>);

/// Una línea del cajón: el título de un grupo, un renglón (por su lugar en `renglones`) o el «…» de los worktrees que
/// se leen.
pub(crate) enum Linea {
    /// El grupo `n` (1, «Abiertos»; 2, «Todos») con `cuantos` proyectos.
    Grupo {
        n: u8,
        cuantos: usize,
    },
    Renglon(usize),
    Cargando,
}

/// El título del grupo `n`, en mayúsculas (D8).
fn titulo(n: u8) -> &'static str {
    if n == 1 { "ABIERTOS" } else { "TODOS" }
}

/// Los renglones del cajón con lo pedido en `buscar`, que se encuentra en el nombre, la rama o la ruta sin importar las
/// mayúsculas ni los acentos (`plano`). Un proyecto abierto que se encuentra por su nombre o su ruta va con todos sus
/// worktrees y «+ nuevo worktree»; uno que se encuentra solo por alguno de sus worktrees, con esos nada más. «Sueltas»
/// cierra los abiertos si tiene pestañas y se encuentra por su nombre o por el nombre o la carpeta de alguna de ellas.
/// Es puro: los worktrees y lo que falta son los que ya leyó el hilo (`App::cajon`).
pub fn filas(app: &App, buscar: &str) -> Vec<Fila> {
    let pedido = plano(buscar.trim());
    let hay = |texto: &str| plano(texto).contains(&pedido);
    let leidos = app.cajon.leidos.as_ref();
    let mut abiertos: Vec<ProyectoId> = caras_del_riel(app)
        .into_iter()
        .map(|c| c.id)
        .filter(|id| matches!(id, ProyectoId::Repo(_)))
        .collect();
    if let Some(arriba) = &app.cajon.arriba
        && let Some(i) = abiertos.iter().position(|id| id == arriba)
    {
        let id = abiertos.remove(i);
        abiertos.insert(0, id);
    }
    let mut filas = Vec::new();
    // Las pestañas de `id` que se encuentran por su nombre, su rama o su carpeta, o todas si se encontró él.
    let pestanas = |id: &ProyectoId, propio: bool| -> Vec<Fila> {
        app.tabs
            .iter()
            .filter(|t| &t.proyecto == id)
            .filter(|t| {
                propio
                    || hay(&app.label_of(t))
                    || t.rama.as_deref().is_some_and(&hay)
                    || carpeta(app, t).is_some_and(|d| hay(&d.to_string_lossy()))
            })
            .map(|t| Fila::Pestana(t.serie))
            .collect()
    };
    for id in &abiertos {
        let ProyectoId::Repo(root) = id else {
            continue;
        };
        let propio = hay(&app.proyectos.nombre(id)) || hay(&root.to_string_lossy());
        if app.cajon.pestanas {
            let suyas = pestanas(id, propio);
            if propio || !suyas.is_empty() {
                filas.push(Fila::Abierto {
                    id: id.clone(),
                    worktrees: Vec::new(),
                });
                filas.extend(suyas);
            }
            continue;
        }
        let worktrees: Vec<Worktree> = leidos
            .and_then(|l| l.worktrees.get(id))
            .into_iter()
            .flatten()
            .filter(|w| {
                propio || w.rama.as_deref().is_some_and(&hay) || hay(&w.dir.to_string_lossy())
            })
            .cloned()
            .collect();
        if propio || !worktrees.is_empty() {
            filas.push(Fila::Abierto {
                id: id.clone(),
                worktrees,
            });
        }
        if propio {
            filas.push(Fila::NuevoWorktree(id.clone()));
        }
    }
    let sueltas = || {
        app.tabs
            .iter()
            .filter(|t| t.proyecto == ProyectoId::Sueltas)
    };
    let n = sueltas().count();
    if n > 0
        && (hay(&app.proyectos.nombre(&ProyectoId::Sueltas))
            || sueltas().any(|tab| {
                hay(&app.label_of(tab))
                    || carpeta(app, tab).is_some_and(|d| hay(&d.to_string_lossy()))
            }))
    {
        filas.push(Fila::Sueltas(n));
        if app.cajon.pestanas {
            let id = ProyectoId::Sueltas;
            filas.extend(pestanas(&id, hay(&app.proyectos.nombre(&id))));
        }
    }
    let ahora = ahora();
    for p in app.proyectos.recientes() {
        let ProyectoId::Repo(root) = &p.id else {
            continue;
        };
        if abiertos.contains(&p.id)
            || !(hay(&app.proyectos.nombre(&p.id)) || hay(&root.to_string_lossy()))
        {
            continue;
        }
        filas.push(Fila::Todo {
            id: p.id.clone(),
            hace: cuando(p.usado, ahora),
            existe: leidos.is_none_or(|l| !l.faltan.contains(&p.id)),
        });
    }
    if hay(ABRIR) {
        filas.push(Fila::AbrirCarpeta);
    }
    filas
}

/// Los segundos desde 1970 de ahora.
fn ahora() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Cuándo se usó por última vez un proyecto usado en `usado`, visto en `ahora` (`hace`). Uno que nunca se usó (entró al
/// rehacer la sesión) no dice cuándo.
fn cuando(usado: u64, ahora: u64) -> String {
    if usado == 0 {
        String::new()
    } else {
        hace(ahora.saturating_sub(usado))
    }
}

/// Cuánto hace, como se dice: «hace un momento», «hace 5 min», «hace 2 h», «hace 3 días», «hace 2 sem», «hace 4
/// meses», «hace 1 año».
pub fn hace(segundos: u64) -> String {
    const MIN: u64 = 60;
    const HORA: u64 = 60 * MIN;
    const DIA: u64 = 24 * HORA;
    let (n, uno, varios) = match segundos {
        s if s < MIN => return "hace un momento".into(),
        s if s < HORA => (s / MIN, "min", "min"),
        s if s < DIA => (s / HORA, "h", "h"),
        s if s < 7 * DIA => (s / DIA, "día", "días"),
        s if s < 30 * DIA => (s / (7 * DIA), "sem", "sem"),
        s if s < 365 * DIA => (s / (30 * DIA), "mes", "meses"),
        s => (s / (365 * DIA), "año", "años"),
    };
    format!("hace {n} {}", if n == 1 { uno } else { varios })
}

/// Los renglones que se eligen, en orden: cada fila y, bajo un proyecto abierto, cada uno de sus worktrees.
pub(crate) fn renglones(filas: &[Fila]) -> Vec<Renglon> {
    filas
        .iter()
        .enumerate()
        .flat_map(|(f, fila)| {
            let worktrees = match fila {
                Fila::Abierto { worktrees, .. } => worktrees.len(),
                _ => 0,
            };
            std::iter::once((f, None)).chain((0..worktrees).map(move |w| (f, Some(w))))
        })
        .collect()
}

/// Lo que distingue a un renglón aunque cambie de lugar o se sepa más de él: su fila sin lo que trae el hilo (los
/// worktrees, si sigue en el disco) y, si es un worktree, su carpeta.
fn clave(filas: &[Fila], (f, w): Renglon) -> (Fila, Option<PathBuf>) {
    match (&filas[f], w) {
        (Fila::Abierto { id, worktrees }, w) => (
            Fila::Abierto {
                id: id.clone(),
                worktrees: Vec::new(),
            },
            w.map(|w| worktrees[w].dir.clone()),
        ),
        (Fila::Todo { id, hace, .. }, _) => (
            Fila::Todo {
                id: id.clone(),
                hace: hace.clone(),
                existe: true,
            },
            None,
        ),
        (fila, _) => (fila.clone(), None),
    }
}

/// Las líneas del cajón: el título de cada grupo antes de su primer renglón, con cuántos proyectos lleva, y el «…»
/// bajo cada proyecto abierto mientras se leen sus worktrees (`cargando`). «+ abrir carpeta…» va sin grupo.
fn lineas_de(filas: &[Fila], renglones: &[Renglon], cargando: bool) -> Vec<Linea> {
    let grupo = |f: &Fila| match f {
        Fila::AbrirCarpeta => 0,
        Fila::Todo { .. } => 2,
        _ => 1,
    };
    // «+ nuevo worktree» y las pestañas no son proyectos.
    let cuantos = |n: u8| {
        filas
            .iter()
            .filter(|f| grupo(f) == n && !matches!(f, Fila::NuevoWorktree(_) | Fila::Pestana(_)))
            .count()
    };
    let mut lineas = Vec::new();
    let mut antes = None;
    for (k, &(f, w)) in renglones.iter().enumerate() {
        let n = grupo(&filas[f]);
        if antes != Some(n) && n > 0 {
            lineas.push(Linea::Grupo {
                n,
                cuantos: cuantos(n),
            });
            antes = Some(n);
        }
        lineas.push(Linea::Renglon(k));
        if cargando && w.is_none() && matches!(filas[f], Fila::Abierto { .. }) {
            lineas.push(Linea::Cargando);
        }
    }
    lineas
}

/// Lo que mide de alto la línea `l`: un grupo, un proyecto, un worktree (o su «…») o «+ nuevo worktree».
fn alto(l: &Linea, filas: &[Fila], renglones: &[Renglon]) -> f32 {
    match l {
        Linea::Grupo { .. } => GRUPO_H,
        Linea::Cargando => WT_H,
        Linea::Renglon(k) => match (&filas[renglones[*k].0], renglones[*k].1) {
            (Fila::Abierto { .. }, Some(_)) | (Fila::Pestana(_), _) => WT_H,
            (Fila::NuevoWorktree(_), _) => MAS_H,
            _ => OP_H,
        },
    }
}

/// Lo que piden de alto `lineas`; sin ninguna, el renglón de «nada coincide».
fn alto_total(lineas: &[Linea], filas: &[Fila], renglones: &[Renglon]) -> f32 {
    if lineas.is_empty() {
        return OP_H;
    }
    lineas.iter().map(|l| alto(l, filas, renglones)).sum()
}

/// La hoja del cajón con `chrome`, para líneas que piden `alto`: `DESDE_RIEL` a la derecha del riel y
/// `BAJO_ENCABEZADO` bajo el encabezado, `W` de ancho, y de alto lo que piden sus líneas sin pasar del cuerpo. También
/// cuánto alto queda para las líneas.
fn rect(chrome: &Chrome, alto: f32) -> (Rect, f32) {
    let x = chrome.rail.x + chrome.rail.w + DESDE_RIEL;
    let y = chrome.header.y + chrome.header.h + BAJO_ENCABEZADO;
    let body = chrome.body;
    let fixed = 2.0 + PAD_TOP + FIELD_H + PAD_BOTTOM;
    let room = (body.y + body.h - y - fixed).max(0.0);
    let at = Rect {
        x,
        y,
        w: W.min(body.x + body.w - x).max(0.0),
        h: fixed + alto.min(room),
    };
    (at, room)
}

/// Lo que mide de ancho lo de adentro de una hoja de `w`: sin su borde ni sus márgenes.
fn contenido_w(w: f32) -> f32 {
    (w - 2.0 - 2.0 * PAD_X).max(0.0)
}

/// ⌫ al final de `s`, como en un `text_input`: la última letra (grafema), o con `palabra` la última palabra.
fn borra(s: &mut String, palabra: bool) {
    let v = text_input::Value::new(s);
    let hasta = if palabra {
        v.previous_start_of_word(v.len())
    } else {
        v.len().saturating_sub(1)
    };
    *s = v.until(hasta).to_string();
}

/// Las líneas que se ven en `room` de alto, de las que miden `altos`: todas si caben; si no, las que dejan ver la línea
/// `en`, la del renglón elegido.
fn ventana(altos: &[f32], en: usize, room: f32) -> Range<usize> {
    let suma = |r: Range<usize>| altos[r].iter().sum::<f32>();
    if suma(0..altos.len()) <= room {
        return 0..altos.len();
    }
    let en = en.min(altos.len() - 1);
    let mut start = 0;
    while start < en && suma(start..en + 1) > room {
        start += 1;
    }
    let mut end = start;
    while end < altos.len() && suma(start..end + 1) <= room {
        end += 1;
    }
    start..end
}

/// `texto` para buscar: en minúsculas y sin acentos, venga compuesto (NFC) o con la marca aparte (NFD, como las rutas
/// de la Mac).
pub(crate) fn plano(texto: &str) -> String {
    texto
        .chars()
        .flat_map(plain)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect()
}

/// La carpeta del panel con foco de `tab` (`carpeta_de`).
pub(crate) fn carpeta<'a>(app: &'a App, tab: &Tab) -> Option<&'a Path> {
    carpeta_de(app, tab.focus)
}

/// La carpeta del panel `pane`, la que ya se sabe: la de OSC 7 o la que se le preguntó al sistema. No pregunta nada.
pub(crate) fn carpeta_de(app: &App, pane: PaneId) -> Option<&Path> {
    let slot = app.panes.get(&pane)?;
    slot.pwd.as_deref().or(slot.proc_cwd.as_deref())
}

/// El worktree donde cae `dir`: el de carpeta más larga que la contiene.
pub(crate) fn worktree_de(dir: &Path, worktrees: &[Worktree]) -> Option<usize> {
    worktrees
        .iter()
        .enumerate()
        .filter(|(_, w)| dir.starts_with(&w.dir))
        .max_by_key(|(_, w)| w.dir.components().count())
        .map(|(i, _)| i)
}

/// El worktree de `worktrees` donde está la pestaña activa, si es de `id`: el que lleva «aquí».
pub(crate) fn aqui(app: &App, id: &ProyectoId, worktrees: &[Worktree]) -> Option<usize> {
    let tab = app.tabs.get(app.active).filter(|t| &t.proyecto == id)?;
    worktree_de(carpeta(app, tab)?, worktrees)
}

/// Lo primero que hace el hilo del cajón: los worktrees de cada proyecto `abiertos` (sin los que ya no están en el
/// disco, que git todavía lista) y cuáles de `lista` ya no están. Corre git y lee el disco: nunca en el hilo de la
/// interfaz.
pub(crate) fn leer(abiertos: &[ProyectoId], lista: &[ProyectoId]) -> Leidos {
    let mut leidos = Leidos::default();
    for id in abiertos {
        if let ProyectoId::Repo(root) = id {
            let de = worktrees(root)
                .unwrap_or_default()
                .into_iter()
                .filter(|w| w.dir.is_dir())
                .collect();
            leidos.worktrees.insert(id.clone(), de);
        }
    }
    leidos.faltan = lista
        .iter()
        .filter(|id| matches!(id, ProyectoId::Repo(root) if !root.exists()))
        .cloned()
        .collect();
    leidos
}

/// Lo segundo que hace el hilo del cajón, tras entregar la lista (`leer`): cuántos cambios tiene cada worktree de
/// `leidos` (`git status`). Corre procesos: nunca en el hilo de la interfaz.
pub(crate) fn contar(leidos: Leidos) -> Leidos {
    contar_con(leidos, cambios)
}

/// `contar` con `cuenta`: `A_LA_VEZ` hilos se reparten los worktrees, uno por uno. Un worktree que no se pudo contar
/// (git falló o su hilo se cayó) se queda sin cuenta, y un hilo que no se pudo crear deja su parte a los demás: lo que
/// se pierde es la cuenta, nunca la lista.
fn contar_con(mut leidos: Leidos, cuenta: impl Fn(&Path) -> Option<u32> + Sync) -> Leidos {
    let dirs: Vec<PathBuf> = leidos
        .worktrees
        .values()
        .flatten()
        .map(|w| w.dir.clone())
        .collect();
    let siguiente = AtomicUsize::new(0);
    let contados = Mutex::new(HashMap::new());
    let trabajo = || {
        while let Some(dir) = dirs.get(siguiente.fetch_add(1, Ordering::Relaxed)) {
            if let Some(n) = cuenta(dir) {
                contados
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(dir.clone(), n);
            }
        }
    };
    thread::scope(|s| {
        let hilos: Vec<_> = (0..A_LA_VEZ.min(dirs.len()))
            .filter_map(|_| thread::Builder::new().spawn_scoped(s, trabajo).ok())
            .collect();
        // Se esperan a mano: el que se cayó vuelve como `Err` y el resto sigue.
        for hilo in hilos {
            let _ = hilo.join();
        }
    });
    leidos.cambios = contados
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    leidos
}

/// Lo que hace el hilo de «+ nuevo worktree»: lo crea (`crear_worktree`) y ubica su carpeta, para abrir ahí una
/// pestaña de su proyecto (`Message::Ubicada`); si git no pudo, su error. Corre git: nunca en el hilo de la interfaz.
pub(crate) fn creado(root: PathBuf, rama: String) -> Message {
    match crear_worktree(&root, &rama) {
        Ok(dir) => ubicada(dir, None),
        Err(err) => Message::WorktreeFallido(err),
    }
}

impl App {
    /// Abre el cajón vacío, con `arriba` primero en «Abiertos» y el foco en su campo, y manda a leer los worktrees en
    /// un hilo; si ya está arriba, lo cierra.
    pub(crate) fn abrir_cajon(&mut self, arriba: Option<ProyectoId>) -> Task<Message> {
        if self.cajon_open() {
            self.layers.close(self.now);
            return Task::none();
        }
        let pedido = self.cajon.pedido + 1;
        self.cajon = Cajon {
            pedido,
            // Con un proyecto arriba se pidieron sus worktrees.
            pestanas: self.cajon_pestanas && arriba.is_none(),
            arriba,
            vista: self.cajon_vim,
            ..Cajon::default()
        };
        self.layers.open(Layer::Cajon, self.now);
        // Los mismos abiertos que muestra `filas`; con sus pestañas, no hay worktrees que leer.
        let abiertos: Vec<ProyectoId> = caras_del_riel(self)
            .into_iter()
            .map(|c| c.id)
            .filter(|id| matches!(id, ProyectoId::Repo(_)) && !self.cajon.pestanas)
            .collect();
        let lista: Vec<ProyectoId> = self.proyectos.todos.iter().map(|p| p.id.clone()).collect();
        // Primero la lista, tan pronto como la da git; luego, con el mismo pedido, cuántos cambios tiene cada worktree.
        // Si el hilo de la lista se cae, vuelve vacía: sin worktrees y sin nada que atenuar; si se cae el de las
        // cuentas, la lista se queda sin ellas.
        let lectura = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || leer(&abiertos, &lista))
                    .await
                    .unwrap_or_default()
            },
            |leidos| leidos,
        )
        .then(move |leidos: Leidos| {
            let sin_cuentas = leidos.clone();
            Task::done(Message::WorktreesListos(pedido, leidos.clone())).chain(Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || contar(leidos))
                        .await
                        .unwrap_or(sin_cuentas)
                },
                move |leidos| Message::WorktreesListos(pedido, leidos),
            ))
        });
        if self.cajon.vista {
            return lectura;
        }
        Task::batch([operation::focus(CAMPO), lectura])
    }

    /// Si el cajón está en modo vista y las letras mueven: con el campo «Rama» abierto, se escriben en él.
    fn cajon_en_vista(&self) -> bool {
        self.cajon_open() && self.cajon.vista && self.cajon.rama.is_none()
    }

    /// Si con `[cajon] vim` se está escribiendo en el cajón, en su buscador o en «Rama»: Esc vuelve a la vista.
    pub(crate) fn cajon_escribiendo(&self) -> bool {
        self.cajon_open() && self.cajon_vim && !self.cajon_en_vista()
    }

    /// Las teclas del modo vista, por el carácter que dan (`/` pide ⇧ en muchos teclados): `j` y `k` mueven, `g` y `G`
    /// van al primero y al último, `l` elige, como Enter, e `i` o `/` pasan a buscar. Las demás no hacen nada, y por
    /// eso `:i` también busca.
    pub(crate) fn cajon_vim_key(&self, key: &Key, modifiers: Modifiers) -> Option<Message> {
        if !self.cajon_en_vista() || !(modifiers - Modifiers::SHIFT).is_empty() {
            return None;
        }
        let Key::Character(c) = key else {
            return None;
        };
        let en = self.cajon.chosen as i32;
        match c.as_str() {
            "j" => Some(Message::CajonMover(1)),
            "k" => Some(Message::CajonMover(-1)),
            "g" => Some(Message::CajonMover(-en)),
            "G" => {
                let n = renglones(&filas(self, &self.cajon.buscar)).len() as i32;
                Some(Message::CajonMover(n - 1 - en))
            }
            "l" => Some(Message::CajonElegir(self.cajon.chosen)),
            "i" | "/" => Some(Message::CajonInsertar),
            _ => None,
        }
    }

    /// Del modo vista a escribir en el buscador, tras lo que ya se buscaba.
    pub(crate) fn cajon_insertar(&mut self) -> Task<Message> {
        if !self.cajon_en_vista() {
            return Task::none();
        }
        self.cajon.vista = false;
        Task::batch([
            operation::focus(CAMPO),
            operation::move_cursor_to_end(CAMPO),
        ])
    }

    /// De escribir al modo vista: lo buscado sigue filtrando y el elegido no cambia. El campo «Rama» se cierra.
    pub(crate) fn cajon_vista(&mut self) -> Task<Message> {
        if !self.cajon_escribiendo() {
            return Task::none();
        }
        self.cajon.vista = true;
        self.cajon.rama = None;
        self.suelta_el_foco_de_la_capa()
    }

    fn cajon_open(&self) -> bool {
        self.layers.top() == Some(&Layer::Cajon)
    }

    /// Volvió lo que leyó el hilo (dos veces por pedido: la lista y luego la lista con sus cambios): si es del último
    /// pedido, los worktrees se ven y lo que falta se atenúa; si no, se descarta. Los renglones nuevos corren a los
    /// demás: el elegido sigue siendo el mismo, en su lugar nuevo.
    pub(crate) fn worktrees_listos(&mut self, pedido: u64, leidos: Leidos) {
        if pedido != self.cajon.pedido {
            return;
        }
        let antes = filas(self, &self.cajon.buscar);
        let elegido = renglones(&antes)
            .get(self.cajon.chosen)
            .map(|&r| clave(&antes, r));
        self.cajon.leidos = Some(leidos);
        let ahora = filas(self, &self.cajon.buscar);
        if let Some(i) = elegido.and_then(|k| {
            renglones(&ahora)
                .into_iter()
                .position(|r| clave(&ahora, r) == k)
        }) {
            self.cajon.chosen = i;
        }
    }

    /// El renglón que se elige al buscar: el primero o, si su proyecto solo salió por una pestaña suya, esa pestaña.
    fn cajon_primero(&self) -> usize {
        let filas = filas(self, &self.cajon.buscar);
        let id = match filas.first() {
            Some(Fila::Abierto { id, .. }) => id.clone(),
            Some(Fila::Sueltas(_)) => ProyectoId::Sueltas,
            _ => return 0,
        };
        let pedido = plano(self.cajon.buscar.trim());
        let ruta = match &id {
            ProyectoId::Repo(root) => plano(&root.to_string_lossy()),
            ProyectoId::Sueltas => String::new(),
        };
        let propio = plano(&self.proyectos.nombre(&id)).contains(&pedido) || ruta.contains(&pedido);
        usize::from(!propio && matches!(filas.get(1), Some(Fila::Pestana(_))))
    }

    /// Lo escrito: vuelve a filtrar y elige el primero (`cajon_primero`).
    pub(crate) fn cajon_buscar(&mut self, buscar: String) {
        if !self.cajon_open() {
            return;
        }
        self.cajon.buscar = buscar;
        self.cajon.chosen = self.cajon_primero();
        self.cajon.rama = None;
        self.cajon.quitar = None;
    }

    /// Elige el renglón `step` más abajo (arriba si es negativo), dando la vuelta. El campo «Rama» vuelve a ser
    /// «+ nuevo worktree», y el foco, al de buscar: también el de Tab, que se quedaría en un renglón que ya no es el
    /// elegido (F11).
    pub(crate) fn cajon_mover(&mut self, step: i32) -> Task<Message> {
        if !self.cajon_open() {
            return Task::none();
        }
        let n = renglones(&filas(self, &self.cajon.buscar)).len();
        if n == 0 {
            return Task::none();
        }
        let c = &mut self.cajon;
        c.chosen = (c.chosen as i64 + i64::from(step)).rem_euclid(n as i64) as usize;
        c.quitar = None;
        c.rama = None;
        Layer::Cajon.foco_id().map_or_else(Task::none, |capa| {
            tocable::quita_foco(capa, Some(CAMPO.into()))
        })
    }

    /// Hace lo del renglón `i`: un proyecto abierto pasa a ser el activo; un worktree va a la pestaña que está en su
    /// carpeta o abre una ahí; un proyecto de «Todos» abre su Mesa entera (P3) o, sin Mesa, una pestaña en su raíz, y si
    /// ya no está en el disco, lo dice en el pie y nada más; «Sueltas» pasa a ser el activo como con un clic en su 道
    /// del riel (`elegir_proyecto`, D4). Todos cierran el cajón.
    /// «+ nuevo worktree» se vuelve el campo «Rama», y «+ abrir carpeta…» abre el selector (`elegir_carpeta`).
    ///
    /// Con ⌘, Alt o Ctrl apretados no elige: el campo dispara su `on_submit` con cualquier Enter, como en la paleta.
    pub(crate) fn cajon_elegir(&mut self, i: usize) -> Task<Message> {
        let m = self.modifiers;
        if !self.cajon_open() || m.logo() || m.alt() || m.control() {
            return Task::none();
        }
        let filas = filas(self, &self.cajon.buscar);
        let Some(&(f, w)) = renglones(&filas).get(i) else {
            return Task::none();
        };
        self.cajon.chosen = i;
        match (&filas[f], w) {
            (Fila::NuevoWorktree(id), _) => {
                // Un clic en el campo que ya está no borra lo escrito.
                if self.cajon.rama.as_ref().is_none_or(|(de, _)| de != id) {
                    self.cajon.rama = Some((id.clone(), String::new()));
                }
                return operation::focus(RAMA);
            }
            (
                Fila::Todo {
                    id: ProyectoId::Repo(root),
                    existe: false,
                    ..
                },
                _,
            ) => {
                self.inform(format!("Ya no está: {}", root.display()), CONFIRM_WINDOW);
                return Task::none();
            }
            _ => {}
        }
        self.layers.close(self.now);
        self.cajon.rama = None;
        match (&filas[f], w) {
            (Fila::Abierto { id, worktrees }, Some(w)) => self.ir_al_worktree(id, worktrees, w),
            (Fila::Abierto { id, .. }, None) => self.cambiar_proyecto(id.clone()),
            (
                Fila::Todo {
                    id: id @ ProyectoId::Repo(root),
                    ..
                },
                _,
            ) => match self.proyectos.mesa(id).map(|m| m.tabs.len()) {
                Some(n) if n > 0 => {
                    let todas: Vec<usize> = (0..n).collect();
                    crate::mesa::abrir(self, &id.clone(), &todas)
                }
                _ => self.abrir_en(root.clone(), None),
            },
            (Fila::Sueltas(_), _) => self.elegir_proyecto(ProyectoId::Sueltas),
            (Fila::Pestana(serie), _) => {
                self.ir_a_la_pestana(*serie);
                Task::none()
            }
            (Fila::AbrirCarpeta, _) => elegir_carpeta(),
            (Fila::Todo { .. } | Fila::NuevoWorktree(_), _) => Task::none(),
        }
    }

    /// Va a la pestaña `serie`. Si es de otro proyecto, la fila cambia a él, y como se pidió, se toca en la lista.
    fn ir_a_la_pestana(&mut self, serie: u64) {
        let Some(t) = self.tabs.iter().position(|t| t.serie == serie) else {
            return;
        };
        let id = self.tabs[t].proyecto.clone();
        let otro = id != self.proyecto_activo;
        self.activar(t);
        if otro {
            self.tocar(&id, None);
        }
    }

    /// Va a la pestaña de `id` que está en el worktree `w`: la activa si lo está, si no la primera; si ninguna, abre
    /// una en su carpeta (`abrir_en`).
    pub(crate) fn ir_al_worktree(
        &mut self,
        id: &ProyectoId,
        worktrees: &[Worktree],
        w: usize,
    ) -> Task<Message> {
        let en = |app: &App, t: &Tab| {
            &t.proyecto == id && carpeta(app, t).and_then(|d| worktree_de(d, worktrees)) == Some(w)
        };
        let activa = self
            .tabs
            .get(self.active)
            .is_some_and(|t| en(self, t))
            .then_some(self.active);
        match activa.or_else(|| self.tabs.iter().position(|t| en(self, t))) {
            Some(t) => {
                // Si es de otro proyecto, la fila cambia a él, y como se pidió, se toca en la lista.
                let otro = self.tabs[t].proyecto != self.proyecto_activo;
                self.activar(t);
                if otro {
                    self.tocar(id, None);
                }
                Task::none()
            }
            None => self.abrir_en(worktrees[w].dir.clone(), None),
        }
    }

    /// Quita `id` de la lista, a la segunda vez que se pide: la primera, su renglón lo pregunta (`QUITAR`). Su carpeta no
    /// se toca; se pierden su nombre, su cara, su grabado y su Mesa, y si se vuelve a abrir entra como nuevo. Uno con
    /// pestañas no se quita, porque la primera que se toque lo regresaría: el pie lo dice.
    pub(crate) fn cajon_quitar(&mut self, id: ProyectoId) {
        if !self.cajon_open() {
            return;
        }
        if self.tabs.iter().any(|t| t.proyecto == id) {
            let nombre = self.proyectos.nombre(&id);
            self.inform(
                format!("Cierra las pestañas de {nombre} para quitarlo de la lista"),
                CONFIRM_WINDOW,
            );
            return;
        }
        if self.cajon.quitar.as_ref() != Some(&id) {
            self.cajon.quitar = Some(id);
            return;
        }
        self.cajon.quitar = None;
        self.proyectos.quitar(&id);
        self.proyectos_changed = true;
        self.caras.remove(&id);
        let n = renglones(&filas(self, &self.cajon.buscar)).len();
        self.cajon.chosen = self.cajon.chosen.min(n.saturating_sub(1));
    }

    /// Lo escrito en el campo «Rama».
    pub(crate) fn cajon_rama(&mut self, rama: String) {
        if let Some((_, escrita)) = &mut self.cajon.rama {
            *escrita = rama;
        }
    }

    /// Enter en el campo «Rama» del cajón o del panel del proyecto fijo: crea el worktree en un hilo (`creado`); al
    /// volver se abre la pestaña ahí, o el error de git va al pie. El cajón se cierra; el panel se queda, y vuelve a
    /// leer sus worktrees cuando el nuevo ya está. Una rama vacía no hace nada.
    pub(crate) fn nuevo_worktree(&mut self, id: ProyectoId, rama: String) -> Task<Message> {
        let m = self.modifiers;
        let rama = rama.trim().to_owned();
        let ProyectoId::Repo(root) = &id else {
            return Task::none();
        };
        let root = root.clone();
        let panel = self.layers.top() == Some(&Layer::Proyecto(id.clone()));
        if !(self.cajon_open() || panel) || m.logo() || m.alt() || m.control() || rama.is_empty() {
            return Task::none();
        }
        let crear = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || creado(root, rama))
                    .await
                    .unwrap_or_else(|_| {
                        Message::WorktreeFallido("se cayó el hilo que lo creaba".into())
                    })
            },
            |m| m,
        );
        if panel {
            self.panel_rama = None;
            return crear.chain(self.leer_proyecto(&id, true));
        }
        self.layers.close(self.now);
        self.cajon.rama = None;
        crear
    }

    /// ↑, ↓ y Enter sin modificadores, mientras el cajón está arriba. Enter llega por aquí solo si ningún campo tiene
    /// el foco: si lo tiene, se lo queda (`on_submit`). ⌘E (Ctrl+Shift+E en Linux) abre la hoja «Nombre y cara» del
    /// proyecto del renglón elegido, y ⌘D (Ctrl+Shift+D) lo quita de la lista (`cajon_quitar`); sobre «Sueltas», nada.
    pub(crate) fn cajon_key(&self, key: &Key, modifiers: Modifiers) -> Option<Message> {
        let con = match self.os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL | Modifiers::SHIFT,
        };
        let letra = |l: &str| {
            modifiers == con && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case(l))
        };
        if letra("e") {
            return self.proyecto_elegido().map(Message::EditarProyecto);
        }
        if letra("d") {
            return self.proyecto_elegido().map(Message::CajonQuitar);
        }
        if !modifiers.is_empty() {
            return None;
        }
        match key {
            Key::Named(Named::ArrowUp) => Some(Message::CajonMover(-1)),
            Key::Named(Named::ArrowDown) => Some(Message::CajonMover(1)),
            Key::Named(Named::Enter) => Some(match &self.cajon.rama {
                Some((id, rama)) => Message::NuevoWorktree(id.clone(), rama.clone()),
                None => Message::CajonElegir(self.cajon.chosen),
            }),
            _ => None,
        }
    }

    /// El proyecto del renglón elegido: el suyo, el de su worktree o el de su «+ nuevo worktree». «Sueltas» no cuenta:
    /// no tiene «Nombre y cara».
    fn proyecto_elegido(&self) -> Option<ProyectoId> {
        let filas = filas(self, &self.cajon.buscar);
        let &(f, _) = renglones(&filas).get(self.cajon.chosen)?;
        match &filas[f] {
            Fila::Abierto { id, .. } | Fila::NuevoWorktree(id) | Fila::Todo { id, .. } => {
                Some(id.clone())
            }
            Fila::Pestana(serie) => self
                .tabs
                .iter()
                .find(|t| t.serie == *serie)
                .map(|t| t.proyecto.clone())
                .filter(|id| matches!(id, ProyectoId::Repo(_))),
            Fila::Sueltas(_) | Fila::AbrirCarpeta => None,
        }
    }

    /// Lo que se escribe con el foco en un renglón (por Tab), que no se quedó ningún campo: vuelve al campo, al de la
    /// rama si está abierto, y se hace ahí, como en Spotlight. Una letra se escribe al final y ⌫ borra la última, o la
    /// última palabra con ⌥ (Ctrl en Linux), como en el campo. Una tecla muerta («´») solo devuelve el foco: sin un
    /// campo enfocado no hay IME (winit no llama a `interpretKeyEvents`) y llega sola, sin texto y con `modified_key`
    /// en `Unidentified` (iced no tiene `Key::Dead`). `None` si el cajón no está arriba, con ⌘, con ⌃ (salvo ⌫) o con
    /// una tecla que no escribe (Enter, F5).
    pub(crate) fn cajon_escribe(&mut self, ev: &keyboard::Event) -> Option<Task<Message>> {
        let keyboard::Event::KeyPressed {
            key,
            modified_key,
            modifiers,
            text,
            ..
        } = ev
        else {
            return None;
        };
        if !self.cajon_open() || modifiers.logo() {
            return None;
        }
        // En modo vista las letras no escriben.
        if self.cajon_en_vista() {
            return Some(Task::none());
        }
        if matches!(key, Key::Named(Named::Backspace)) {
            let palabra = match self.os {
                Os::Mac => modifiers.alt(),
                Os::Linux => modifiers.control(),
            };
            return Some(self.cajon_cambia(|s| borra(s, palabra)));
        }
        if modifiers.control() {
            return None;
        }
        if matches!(modified_key, Key::Unidentified) {
            return Some(self.cajon_cambia(|_| {}));
        }
        let t = text
            .as_deref()
            .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))?;
        Some(self.cajon_cambia(|s| s.push_str(t)))
    }

    /// ⌘V con el foco en un renglón del cajón: lo copiado va al final de su campo, como una letra (`cajon_escribe`), y
    /// sin lo de control (saltos de línea, tabs), como lo pega el campo.
    pub(crate) fn cajon_pegado(&mut self, pegado: Option<String>) -> Task<Message> {
        if !self.cajon_open() || self.cajon_en_vista() {
            return Task::none();
        }
        let pegado = pegado.unwrap_or_default();
        self.cajon_cambia(|s| s.extend(pegado.chars().filter(|c| !c.is_control())))
    }

    /// Cambia lo escrito en el campo de la rama, si está abierto, o en el de buscar, y le devuelve el foco.
    fn cajon_cambia(&mut self, cambio: impl FnOnce(&mut String)) -> Task<Message> {
        if let Some((_, rama)) = &mut self.cajon.rama {
            cambio(rama);
            return operation::focus(RAMA);
        }
        let mut buscar = self.cajon.buscar.clone();
        cambio(&mut buscar);
        if buscar != self.cajon.buscar {
            self.cajon_buscar(buscar);
        }
        operation::focus(CAMPO)
    }

    /// Un clic en el cajón fuera de un campo le quita el foco: se le devuelve al que está, para que lo que se escriba
    /// siga llegando al cajón.
    pub(crate) fn keep_cajon_focus(&self) -> Task<Message> {
        if !self.cajon_open()
            || self.cajon_en_vista()
            || !contains(&self.cajon_rect(), self.pointer)
        {
            return Task::none();
        }
        operation::focus(if self.cajon.rama.is_some() {
            RAMA
        } else {
            CAMPO
        })
    }

    /// Las filas, los renglones y las líneas del cajón de ahora.
    fn armado(&self) -> (Vec<Fila>, Vec<Renglon>, Vec<Linea>) {
        let filas = filas(self, &self.cajon.buscar);
        let renglones = renglones(&filas);
        let lineas = lineas_de(
            &filas,
            &renglones,
            self.cajon.leidos.is_none() && !self.cajon.pestanas,
        );
        (filas, renglones, lineas)
    }

    #[cfg(test)]
    pub(crate) fn lineas(&self) -> Vec<Linea> {
        self.armado().2
    }

    /// La hoja del cajón en px lógicos de la ventana.
    pub(crate) fn cajon_rect(&self) -> Rect {
        let (filas, renglones, lineas) = self.armado();
        rect(&self.chrome, alto_total(&lineas, &filas, &renglones)).0
    }

    /// El cajón en el instante del último cuadro (`.cajon`): `look::alzado` con su borde, el buscador y los grupos.
    /// Abierto lleva sus campos y sus renglones se eligen con un clic; el que se va los dibuja como texto, sin un campo
    /// que se quede con el foco mientras se funde.
    pub(crate) fn cajon_view(&self) -> Element<'_, Message> {
        let layer = Layer::Cajon;
        let alpha = self.layers.alpha(&layer, self.now);
        let open = self.cajon_open();
        let (filas, renglones, lineas) = self.armado();
        let altos: Vec<f32> = lineas.iter().map(|l| alto(l, &filas, &renglones)).collect();
        let (at, room) = rect(&self.chrome, alto_total(&lineas, &filas, &renglones));
        let ancho = contenido_w(at.w);
        let caras = caras_del_riel(self);
        let mut list = column![self.campo(alpha, open)];
        if lineas.is_empty() && room >= OP_H {
            list = list.push(caja(
                letra(NOTHING, UI_FONT, OP_SIZE, fade(look::tenue(), alpha)),
                OP_H,
            ));
        }
        let en = lineas
            .iter()
            .position(|l| matches!(l, Linea::Renglon(k) if *k == self.cajon.chosen))
            .unwrap_or(0);
        for l in &lineas[ventana(&altos, en, room)] {
            list = list.push(match l {
                Linea::Grupo { n, cuantos } => grupo(*n, *cuantos, alpha),
                Linea::Cargando => sangria(caja(
                    letra(CARGANDO, UI_FONT, MAS_SIZE, fade(look::tenue(), alpha)),
                    WT_H,
                )),
                Linea::Renglon(k) => {
                    self.renglon(&filas, renglones[*k], *k, &caras, ancho, alpha, open)
                }
            });
        }
        // El borde de 1 px va dentro de la caja: los márgenes empiezan tras él.
        let inside = Padding {
            top: 1.0 + PAD_TOP,
            right: 1.0 + PAD_X,
            bottom: 1.0 + PAD_BOTTOM,
            left: 1.0 + PAD_X,
        };
        let hoja = container(list)
            .padding(inside)
            .width(at.w)
            .height(at.h)
            .clip(true)
            .style(move |_| hoja_estilo(alpha));
        let hoja: Element<'_, Message> = if open { opaque(hoja) } else { hoja.into() };
        let rise = self.layers.rise(&layer, self.now, self.reducir);
        pin(hoja).position(Point::new(at.x, at.y + rise)).into()
    }

    /// El buscador (`.buscar`): 36 px con su borde redondeado, lo buscado a la izquierda y el atajo del cajón a la
    /// derecha (`.buscar kbd`). Mientras se escribe la rama de un worktree, o mientras el cajón se va, lo buscado va
    /// como texto.
    fn campo(&self, alpha: f32, open: bool) -> Element<'_, Message> {
        let buscar = &self.cajon.buscar;
        let vista = self.cajon.vista;
        let placeholder = if self.cajon.pestanas {
            PLACEHOLDER_PESTANAS
        } else {
            PLACEHOLDER
        };
        let field: Element<'_, Message> = if open && self.cajon.rama.is_none() && !vista {
            text_input(placeholder, buscar)
                .id(CAMPO)
                .on_input(Message::CajonBuscar)
                .on_paste(Message::CajonBuscarPegado)
                .on_submit(Message::CajonElegir(self.cajon.chosen))
                .font(UI_FONT)
                .size(FIELD_SIZE)
                .padding(0)
                .style(move |_, _| campo_estilo(alpha))
                .into()
        } else if buscar.is_empty() {
            let dice = if vista {
                PLACEHOLDER_VISTA
            } else {
                placeholder
            };
            letra(dice, UI_FONT, FIELD_SIZE, fade(look::tenue(), alpha)).into()
        } else {
            letra(
                buscar.as_str(),
                UI_FONT,
                FIELD_SIZE,
                fade(look::tinta(), alpha),
            )
            .into()
        };
        let suave = fade(look::linea_suave(), alpha);
        let kbd = container(letra(
            atajo(self.os),
            UI_FONT,
            KBD_SIZE,
            fade(look::apagado(), alpha),
        ))
        .padding(KBD_PAD)
        .style(move |_| container::Style::default().border(borde(suave, KBD_RADIUS)));
        let filo = fade(look::borde(), alpha);
        container(
            row![container(field).width(Fill).clip(true), kbd]
                .align_y(Center)
                .spacing(GAP),
        )
        .width(Fill)
        .height(FIELD_H)
        .padding([0.0, FIELD_PAD])
        .align_y(Center)
        .style(move |_| container::Style::default().border(borde(filo, FIELD_RADIUS)))
        .into()
    }

    /// El renglón `k`, el de la fila `f` (y su worktree `w`), en lo de adentro de un cajón de `ancho`: un `Tocable` que
    /// lo elige con un clic, y el elegido cruza a la pastilla hueso en `MEDIO` (`tocable::pastilla`). Los worktrees y
    /// «+ nuevo worktree» van con sangría, y su pastilla con ellos. Presionado, encoge a `ENCOGE_RENGLON`, como un
    /// renglón grande. El campo «Rama» no se toca: el cursor dice dónde se está.
    #[allow(clippy::too_many_arguments)]
    fn renglon<'a>(
        &'a self,
        filas: &[Fila],
        (f, w): Renglon,
        k: usize,
        caras: &[CaraRiel],
        ancho: f32,
        alpha: f32,
        open: bool,
    ) -> Element<'a, Message> {
        let elegido = k == self.cajon.chosen;
        let del_riel = |id: &ProyectoId| caras.iter().find(|c| &c.id == id);
        let toca = |contenido: Element<'a, Message>, alto: f32, estilo: Estilo| {
            let t = Tocable::new(caja(contenido, alto), estilo.encoge(ENCOGE_RENGLON))
                .elegida(tocable::pastilla().encoge(ENCOGE_RENGLON), elegido)
                .on_press(Some(Message::CajonElegir(k)))
                .inerte(!open)
                .alfa(alpha)
                .reducir(self.reducir)
                .width(Fill)
                .radio(OP_RADIUS);
            Element::new(t)
        };
        match (&filas[f], w) {
            (Fila::Abierto { id, .. }, None) => {
                let (cara, estado) =
                    del_riel(id).map_or((cara_de(self, id), None), |c| (&c.cara, c.estado));
                let valor = estado.map(|s| valor_estado(s, true)).or_else(|| {
                    let hace = cuando(self.usado(id), ahora());
                    (!hace.is_empty()).then(|| Valor::tenue(hace))
                });
                let nombre = (self.proyectos.nombre(id), None);
                let activa = *id == self.proyecto_activo;
                let op = self.op(cara, activa, nombre, valor, ancho, elegido, None, alpha);
                toca(op, OP_H, tocable::op())
            }
            (Fila::Abierto { id, worktrees }, Some(w)) => {
                let (rama, valor) = self.partes_wt(id, worktrees, w, ancho);
                sangria(toca(
                    self.wt(rama, valor, elegido, alpha),
                    WT_H,
                    op_apagado(),
                ))
            }
            (Fila::Pestana(serie), _) => {
                let (nombre, valor) = self.partes_pestana(*serie, ancho);
                sangria(toca(
                    self.wt(nombre, valor, elegido, alpha),
                    WT_H,
                    op_apagado(),
                ))
            }
            (Fila::NuevoWorktree(id), _) => match &self.cajon.rama {
                Some((de, rama)) if de == id && open => {
                    sangria(caja(campo_rama(id, rama, alpha), MAS_H))
                }
                _ => {
                    let texto = letra_suelta(NUEVO, UI_FONT, MAS_SIZE);
                    sangria(toca(texto.into(), MAS_H, op_apagado()))
                }
            },
            (Fila::Todo { id, hace, existe }, _) => {
                // Uno que ya no está en el disco va con el nombre tenue.
                let nombre = (self.proyectos.nombre(id), (!*existe).then(look::tenue));
                let valor = if self.cajon.quitar.as_ref() == Some(id) {
                    Some(Valor {
                        texto: QUITAR.into(),
                        color: look::peligro(),
                        punto: false,
                    })
                } else {
                    (!hace.is_empty()).then(|| Valor::tenue(hace.clone()))
                };
                let quitar = Some(Message::CajonQuitar(id.clone()));
                let op = self.op(
                    cara_de(self, id),
                    false,
                    nombre,
                    valor,
                    ancho,
                    elegido,
                    quitar,
                    alpha,
                );
                toca(op, OP_H, tocable::op())
            }
            (Fila::Sueltas(n), _) => {
                let id = ProyectoId::Sueltas;
                let cara = del_riel(&id).map_or_else(|| cara_de(self, &id), |c| &c.cara);
                let nombre = (self.proyectos.nombre(&id), None);
                let activa = id == self.proyecto_activo;
                let valor = Some(self.valor_sueltas(*n));
                let op = self.op(cara, activa, nombre, valor, ancho, elegido, None, alpha);
                toca(op, OP_H, tocable::op())
            }
            (Fila::AbrirCarpeta, _) => {
                let texto = letra_suelta(ABRIR, UI_FONT, OP_SIZE);
                toca(texto.into(), OP_H, op_apagado())
            }
        }
    }

    /// Lo de adentro de un renglón de proyecto (`.op`) en un cajón de `ancho`: su cara chica (D6; encendida la del
    /// activo, como en el riel), la columna de la marca, su nombre, cortado con «…», y su valor entero a la derecha. El
    /// nombre va sin color, en la tinta de su `Tocable`, que cruza con él; si trae `color` (uno que ya no está en el
    /// disco), va en él. El elegido va en la pastilla hueso: la cara y el nombre con color en negro, la marca «//» en
    /// negro al 45 % y el valor al 65 %, de golpe. Con `quitar`, termina con una × que lo manda.
    #[allow(clippy::too_many_arguments)]
    fn op<'a>(
        &self,
        cara: &Tramada,
        activa: bool,
        (nombre, color): (String, Option<Color>),
        valor: Option<Valor>,
        ancho: f32,
        elegido: bool,
        quitar: Option<Message>,
        alpha: f32,
    ) -> Element<'a, Message> {
        let equis_w = quitar.as_ref().map_or(0.0, |_| GAP + EQUIS_W);
        let valor_w = equis_w + valor.as_ref().map_or(0.0, |v| GAP + self.valor_w(v));
        let room = ancho - 2.0 * OP_PAD - CARA - MARCA_W - 2.0 * GAP - valor_w;
        let nombre = cortar(&nombre, self.avance(OP_SIZE), room);
        let (cara, marca): (Element<'a, Message>, Element<'a, Message>) = if elegido {
            let marca = letra(
                MARCA,
                UI_FONT,
                OP_SIZE,
                fade(look::marca_en_pastilla(), alpha),
            );
            (caras::dibujar_en_pastilla(cara, CARA, alpha), marca.into())
        } else {
            (caras::dibujar(cara, CARA, activa, alpha), space().into())
        };
        let nombre = letra_suelta(nombre, UI_FONT, OP_SIZE);
        let nombre = match color {
            Some(c) => nombre.color(fade(if elegido { look::negro() } else { c }, alpha)),
            None => nombre,
        };
        let mut r = row![
            cara,
            container(marca).width(MARCA_W),
            container(nombre).width(Fill).clip(true)
        ]
        .spacing(GAP)
        .align_y(Center);
        if let Some(v) = valor {
            r = r.push(valor_vista(v, elegido, alpha));
        }
        if let Some(quitar) = quitar {
            // Su renglón le pasa cada evento antes de atenderlo, y se retira si ella lo capturó: apretarla no lo presiona.
            let equis = container(letra_suelta(EQUIS, UI_FONT, OP_SIZE))
                .center_x(EQUIS_W)
                .center_y(Fill);
            let equis = Tocable::new(equis, tocable::cruz(look::tenue()))
                .elegida(cruz_en_pastilla(), elegido)
                .on_press(Some(quitar))
                .inerte(!self.cajon_open())
                .alfa(alpha)
                .reducir(self.reducir)
                .height(Fill);
            r = r.push(Element::new(equis));
        }
        r.into()
    }

    /// Lo de adentro de un renglón de worktree (`.wt`): «rama · línea · valor», la rama en la letra de la terminal y
    /// sin color, en la tinta de su `Tocable`. La línea y el valor del elegido pasan a los de la pastilla de golpe.
    fn wt<'a>(
        &self,
        rama: String,
        valor: Option<Valor>,
        elegido: bool,
        alpha: f32,
    ) -> Element<'a, Message> {
        let linea = if elegido {
            linea_en_pastilla()
        } else {
            look::linea_suave()
        };
        let rama = letra_suelta(rama, grid_font(&self.family), WT_SIZE);
        let mut r = row![rama, raya(Fill, 1.0, fade(linea, alpha))]
            .spacing(GAP)
            .align_y(Center);
        if let Some(v) = valor {
            r = r.push(valor_vista(v, elegido, alpha));
        }
        r.into()
    }

    /// El nombre de la pestaña `serie`, el de su ficha, y su valor en un cajón de `ancho`: «aquí» si es la activa; si
    /// no, el estado más urgente de sus agentes. El nombre se corta como la rama de un worktree (`partes_wt`).
    fn partes_pestana(&self, serie: u64, ancho: f32) -> (String, Option<Valor>) {
        let Some(i) = self.tabs.iter().position(|t| t.serie == serie) else {
            return (String::new(), None);
        };
        let tab = &self.tabs[i];
        let estado = urgent(
            tab.root
                .leaves()
                .into_iter()
                .filter_map(|pane| self.badges.get(&pane).map(|(_, state)| *state)),
        );
        let valor = valor_wt(i == self.active, estado, None);
        let valor_w = valor.as_ref().map_or(0.0, |v| self.valor_w(v));
        let room = ancho - WT_X - OP_PAD - 2.0 * GAP - WT_LINEA_MIN - valor_w;
        let advance = crate::font::advance(&self.family, WT_SIZE);
        (cortar(&self.label_of(tab), advance, room), valor)
    }

    /// La rama del worktree `w` de `id` y su valor (`valor_wt`) en un cajón de `ancho`: el valor se queda entero y la
    /// rama se corta con «…» para que quepan los dos con la línea entre ellos (Review Focus 2).
    fn partes_wt(
        &self,
        id: &ProyectoId,
        worktrees: &[Worktree],
        w: usize,
        ancho: f32,
    ) -> (String, Option<Valor>) {
        let cambios = self
            .cajon
            .leidos
            .as_ref()
            .and_then(|l| l.cambios.get(&worktrees[w].dir))
            .copied();
        let aqui = aqui(self, id, worktrees) == Some(w);
        let valor = valor_wt(aqui, self.estado_wt(id, worktrees, w), cambios);
        let valor_w = valor.as_ref().map_or(0.0, |v| self.valor_w(v));
        let room = ancho - WT_X - OP_PAD - 2.0 * GAP - WT_LINEA_MIN - valor_w;
        let advance = crate::font::advance(&self.family, WT_SIZE);
        (cortar(&nombre_wt(&worktrees[w]), advance, room), valor)
    }

    /// Lo que dice a la derecha el worktree `w` de `id` con `cambios`, sin ser el de «aquí», en `lang` (`dice_de_wt`):
    /// el vistazo de la rama dice lo que el cajón.
    pub(crate) fn dice_wt(
        &self,
        id: &ProyectoId,
        worktrees: &[Worktree],
        w: usize,
        cambios: Option<u32>,
        lang: &str,
    ) -> Option<String> {
        dice_de_wt(self.estado_wt(id, worktrees, w), cambios, lang)
    }

    /// El estado más urgente de los agentes de las pestañas de `id` que están en el worktree `w` (`urgent`).
    fn estado_wt(&self, id: &ProyectoId, worktrees: &[Worktree], w: usize) -> Option<RunState> {
        urgent(
            self.tabs
                .iter()
                .filter(|t| {
                    &t.proyecto == id
                        && carpeta(self, t).and_then(|d| worktree_de(d, worktrees)) == Some(w)
                })
                .flat_map(|t| t.root.leaves())
                .filter_map(|pane| self.badges.get(&pane).map(|(_, state)| *state)),
        )
    }

    /// El valor de «Sueltas» con `n` pestañas (D4, spec §4.5): siempre cuántas son, «1 pestaña» o «N pestañas», con el
    /// punto de «trabajando» si en alguna trabaja un agente.
    fn valor_sueltas(&self, n: usize) -> Valor {
        let trabaja = self
            .tabs
            .iter()
            .filter(|t| t.proyecto == ProyectoId::Sueltas)
            .flat_map(|t| t.root.leaves())
            .any(|pane| matches!(self.badges.get(&pane), Some((_, RunState::Working))));
        let texto = if n == 1 {
            "1 pestaña".into()
        } else {
            format!("{n} pestañas")
        };
        Valor {
            punto: trabaja,
            ..Valor::tenue(texto)
        }
    }

    /// Cuándo se usó `id` por última vez, en segundos desde 1970; 0 si nunca.
    fn usado(&self, id: &ProyectoId) -> u64 {
        self.proyectos
            .todos
            .iter()
            .find(|p| &p.id == id)
            .map_or(0, |p| p.usado)
    }

    /// Lo que mide de ancho el valor `v`, con su punto si lleva.
    fn valor_w(&self, v: &Valor) -> f32 {
        let punto = if v.punto { PUNTO + PUNTO_GAP } else { 0.0 };
        punto + text_width(cells(&v.texto), self.avance(VALOR_SIZE))
    }

    /// Lo que mide una celda de la letra de la interfaz a `size`.
    fn avance(&self, size: f32) -> f32 {
        self.ui_advance * size / UI_SIZE
    }
}

/// Lo que va a la derecha de un renglón (`.op .v`, `.wt .v`): su texto, su color y si lleva el punto de «trabajando».
#[derive(Clone, Debug, PartialEq)]
struct Valor {
    texto: String,
    color: Color,
    punto: bool,
}

impl Valor {
    /// Un valor en `look::tenue`, sin punto: «hace 3 días», «aquí», «3 cambios».
    fn tenue(texto: String) -> Valor {
        Valor {
            texto,
            color: look::tenue(),
            punto: false,
        }
    }
}

/// Lo que dice el estado de los agentes de un proyecto (`de_proyecto`) o de un worktree: «trabajando» con su punto
/// (`valor_vista`); «espera» (el proyecto) o «pide permiso» (el worktree) en ámbar; «terminó» en verde y «falló» en
/// `look::peligro`.
fn valor_estado(estado: RunState, de_proyecto: bool) -> Valor {
    let (texto, color, punto) = match estado {
        RunState::Working => ("trabajando", look::tenue(), true),
        RunState::Blocked if de_proyecto => ("espera", look::ambar(), false),
        RunState::Blocked => ("pide permiso", look::ambar(), false),
        RunState::Done => ("terminó", look::verde(), false),
        RunState::Error => ("falló", look::peligro(), false),
        RunState::Idle => ("en espera", look::tenue(), false),
    };
    Valor {
        texto: texto.into(),
        color,
        punto,
    }
}

/// El valor de un worktree: «aquí» si es el de la pestaña activa; si no, el estado de sus agentes; si no, cuántos
/// cambios tiene, si git los pudo contar.
fn valor_wt(aqui: bool, estado: Option<RunState>, cambios: Option<u32>) -> Option<Valor> {
    if aqui {
        return Some(Valor::tenue(AQUI.into()));
    }
    if let Some(s) = estado {
        return Some(valor_estado(s, false));
    }
    cambios_texto(cambios).map(Valor::tenue)
}

/// Lo que dice `valor_wt` de un worktree que no es el de «aquí», en `lang`: el estado de sus agentes o cuántos
/// cambios tiene. En español es lo mismo que el cajón, que todavía no se traduce.
fn dice_de_wt(estado: Option<RunState>, cambios: Option<u32>, lang: &str) -> Option<String> {
    if let Some(estado) = estado {
        let clave = match estado {
            RunState::Working => "trabajando",
            RunState::Blocked => "wt-pide-permiso",
            RunState::Done => "wt-termino",
            RunState::Error => "wt-fallo",
            RunState::Idle => "wt-en-espera",
        };
        return Some(t(lang, clave).to_owned());
    }
    Some(match cambios? {
        0 => t(lang, "limpio").to_owned(),
        1 => t(lang, "un-cambio").to_owned(),
        n => t(lang, "n-cambios").replace("{n}", &n.to_string()),
    })
}

/// El valor `v` en su letra de 10.5; sobre la pastilla, en `look::valor_en_pastilla`. El punto de «trabajando»
/// (`.op .pt`) va en `look::trabajando` en las dos.
fn valor_vista<'a>(v: Valor, elegido: bool, alpha: f32) -> Element<'a, Message> {
    let color = if elegido {
        look::valor_en_pastilla()
    } else {
        v.color
    };
    let texto = letra(v.texto, UI_FONT, VALOR_SIZE, fade(color, alpha));
    if !v.punto {
        return texto.into();
    }
    let relleno = fade(look::trabajando(), alpha);
    let punto = container(space())
        .width(PUNTO)
        .height(PUNTO)
        .style(move |_| container::Style {
            background: Some(relleno.into()),
            border: Border {
                radius: (PUNTO / 2.0).into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    row![punto, texto].spacing(PUNTO_GAP).align_y(Center).into()
}

/// El atajo del cajón como se lee en su buscador: «⌘P» en la Mac; en Linux, el de `shortcut`.
fn atajo(os: Os) -> String {
    let tecla = shortcut(os, Action::Cajon);
    match os {
        Os::Mac => tecla.replacen("Cmd+", "⌘", 1),
        Os::Linux => tecla.to_owned(),
    }
}

/// El título del grupo `n` con `cuantos` proyectos (`.grupo`): su número en `look::apagado`, su nombre en
/// `look::tenue`, la raya y, a la derecha, cuántos.
fn grupo<'a>(n: u8, cuantos: usize, alpha: f32) -> Element<'a, Message> {
    let texto = |t: String, color: Color| {
        letra(t, UI_FONT, GRUPO_SIZE, fade(color, alpha))
            .line_height(LineHeight::Absolute(GRUPO_LETRA_H.into()))
    };
    let r = row![
        texto(format!("{n:02}"), look::apagado()),
        texto(titulo(n).into(), look::tenue()),
        raya(Fill, 1.0, fade(look::linea_suave(), alpha)),
        texto(cuantos.to_string(), look::tenue())
    ]
    .spacing(GAP)
    .align_y(Center);
    container(r)
        .padding(Padding {
            top: GRUPO_TOP,
            bottom: GRUPO_BOTTOM,
            left: GRUPO_X,
            right: GRUPO_X,
        })
        .width(Fill)
        .height(GRUPO_H)
        .into()
}

/// Un renglón de `alto` con `contenido` entre márgenes de `OP_PAD`, centrado en su alto.
fn caja<'a>(contenido: impl Into<Element<'a, Message>>, alto: f32) -> Element<'a, Message> {
    container(contenido)
        .width(Fill)
        .height(alto)
        .padding([0.0, OP_PAD])
        .align_y(Center)
        .clip(true)
        .into()
}

/// La × de un proyecto de «Todos» sobre la pastilla hueso (H7): sin caja, la letra en `look::valor_en_pastilla`; encima,
/// en negro, porque la tinta de `tocable::cruz` no se vería sobre la tinta; presionada, en `look::marca_en_pastilla` y
/// encogida a `ENCOGE_ICONO`.
fn cruz_en_pastilla() -> Estilo {
    let mut e = tocable::cruz(look::valor_en_pastilla());
    e.encima.tinta = look::negro();
    e.presionado.tinta = look::marca_en_pastilla();
    e
}

/// Un renglón con la letra en `apagado` (`.wt`, «+ nuevo worktree» y «+ abrir carpeta…»): el de un proyecto
/// (`tocable::op`) con su reposo un escalón más abajo. Encima sube a la tinta, y presionado a `suave`, como `.op` y
/// `.renglon` del boceto.
fn op_apagado() -> Estilo {
    let mut e = tocable::op();
    e.reposo.tinta = look::apagado();
    e
}

/// Pide una carpeta con el selector de la Mac y abre ahí una pestaña, del proyecto de la carpeta (`Message::Ubicada`,
/// como `App::abrir_en`). Fuera de git va a «Sueltas», y se dice: no es lo que se espera de «abrir un proyecto».
pub(crate) fn elegir_carpeta() -> Task<Message> {
    // Aquí y no dentro del `async`, que corre en otro hilo.
    let elegida = crate::input::pick_folder();
    Task::future(async move {
        let dir = elegida.await.ok()?;
        let at = dir.clone();
        let abre = tokio::task::spawn_blocking(move || ubicada(at, None))
            .await
            .ok()?;
        Some((dir, abre))
    })
    .then(|elegida| match elegida {
        None => Task::none(),
        Some((dir, abre)) => Task::batch(con_aviso(dir, abre).into_iter().map(Task::done)),
    })
}

/// `abre` y, si la carpeta `dir` no está en un repositorio, el aviso de que va en «Sueltas».
fn con_aviso(dir: PathBuf, abre: Message) -> Vec<Message> {
    let sin_git = matches!(
        &abre,
        Message::Ubicada { ubicacion, .. } if ubicacion.proyecto == ProyectoId::Sueltas
    );
    let aviso = sin_git.then_some(Message::CarpetaSinGit(dir));
    std::iter::once(abre).chain(aviso).collect()
}

/// `renglon` con la sangría de los worktrees (`.wt`): su caja empieza a `WT_X - OP_PAD`, y su texto a `WT_X`.
fn sangria<'a>(renglon: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(renglon)
        .padding(Padding {
            left: WT_X - OP_PAD,
            ..Padding::ZERO
        })
        .into()
}

/// El campo «Rama» de «+ nuevo worktree» de `id`.
fn campo_rama<'a>(id: &ProyectoId, rama: &'a str, alpha: f32) -> Element<'a, Message> {
    text_input(RAMA_PLACEHOLDER, rama)
        .id(RAMA)
        .on_input(Message::CajonRama)
        .on_paste(Message::CajonRamaPegada)
        .on_submit(Message::NuevoWorktree(id.clone(), rama.to_owned()))
        .font(UI_FONT)
        .size(MAS_SIZE)
        .padding(0)
        .style(move |_, _| campo_estilo(alpha))
        .into()
}

/// Un campo sin marco propio, en la letra de la interfaz.
pub(crate) fn campo_estilo(alpha: f32) -> text_input::Style {
    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: fade(look::tenue(), alpha),
        placeholder: fade(look::tenue(), alpha),
        value: fade(look::tinta(), alpha),
        selection: fade(look::oxido(), alpha),
    }
}

/// El nombre de un worktree: su rama o, con HEAD suelto, su carpeta.
pub(crate) fn nombre_wt(w: &Worktree) -> String {
    w.rama.clone().unwrap_or_else(|| {
        w.dir.file_name().map_or_else(
            || w.dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    })
}

/// Una línea en `font` a `size`, sin partirse, en `color`.
fn letra<'a>(content: impl IntoFragment<'a>, font: Font, size: f32, color: Color) -> Text<'a> {
    letra_suelta(content, font, size).color(color)
}

/// `letra` sin color propio: va en la tinta del `Tocable` que la lleva, y cruza con él (H6).
fn letra_suelta<'a>(content: impl IntoFragment<'a>, font: Font, size: f32) -> Text<'a> {
    text(content).font(font).size(size).wrapping(Wrapping::None)
}

/// La hoja del cajón (`.cajon`): `look::alzado` con su borde de 1 px, opaco (`look::filo`), fundidos con `alpha`.
fn hoja_estilo(alpha: f32) -> container::Style {
    container::Style {
        background: Some(fade(look::alzado(), alpha).into()),
        border: borde(fade(look::filo(), alpha), 0.0),
        ..container::Style::default()
    }
}

/// Un borde de 1 px de `color` con esquinas de `radio`.
fn borde(color: Color, radio: f32) -> Border {
    Border {
        color,
        width: 1.0,
        radius: radio.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use iced::advanced::widget::operation::focusable::{Count, count};
    use iced::advanced::widget::operation::{Outcome, scope};
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Location};
    use iced::window::RedrawRequest;
    use iced::{Size, mouse, window};

    use super::*;
    use crate::bindings::{Action, Bindings, Os, Resolved};
    use crate::caras::{kanji_generico, tramar_genericas};
    use crate::header::tests::{extremes, is, px, render, stroke_of};
    use crate::header::{cells, text_width};
    use crate::layers::Layer;
    use crate::look::{
        ALZADO, AMBER, DIM, FILO, INK, KANJI_EN_PASTILLA, LENTO, MARCA_EN_PASTILLA, MEDIO, MUTED,
        NEGRO, RAPIDO, SOFT_INK, VALOR_EN_PASTILLA, sobre,
    };
    use crate::palette::tests::Ui;
    use crate::proyecto::carpeta_nueva;
    use crate::proyecto::tests::{TempDir, git, repo};
    use crate::tab_life::tests::{ready, with_projects};
    use crate::tab_life::ubicada;
    use crate::tocable::FONDO_ENCIMA;

    fn repo_id(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from(format!("/x/{name}")))
    }

    fn ahora() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn wt(dir: &str, rama: &str, principal: bool) -> Worktree {
        Worktree {
            dir: PathBuf::from(dir),
            rama: Some(rama.to_owned()),
            principal,
        }
    }

    /// Lo que habría leído el hilo del cajón: estos worktrees, y nada falta.
    fn leidos(de: &[(&ProyectoId, Vec<Worktree>)]) -> Leidos {
        Leidos {
            worktrees: de
                .iter()
                .map(|(id, w)| ((*id).clone(), w.clone()))
                .collect(),
            faltan: HashSet::new(),
            cambios: HashMap::new(),
        }
    }

    /// Llega lo que leyó el hilo del pedido de ahora.
    fn listos(app: &mut App, leidos: Leidos) {
        let pedido = app.cajon.pedido;
        let _ = app.update(Message::WorktreesListos(pedido, leidos));
    }

    fn todo(id: &ProyectoId, hace: &str, existe: bool) -> Fila {
        Fila::Todo {
            id: id.clone(),
            hace: hace.into(),
            existe,
        }
    }

    fn abierto(id: &ProyectoId, worktrees: Vec<Worktree>) -> Fila {
        Fila::Abierto {
            id: id.clone(),
            worktrees,
        }
    }

    /// Los grupos del cajón de ahora, como se leen: «01 ABIERTOS 3».
    fn secciones(app: &App) -> Vec<String> {
        app.lineas()
            .into_iter()
            .filter_map(|l| match l {
                Linea::Grupo { n, cuantos } => Some(format!("{n:02} {} {cuantos}", titulo(n))),
                _ => None,
            })
            .collect()
    }

    /// Las filas de ahora, sin «+ abrir carpeta…», que va siempre al final.
    fn de_proyectos(app: &App) -> Vec<Fila> {
        let mut filas = filas(app, "");
        filas.retain(|f| *f != Fila::AbrirCarpeta);
        filas
    }

    /// El lugar del renglón que cumple `es` entre los del cajón de ahora.
    fn renglon(app: &App, es: impl Fn(&Fila, Option<&Worktree>) -> bool) -> usize {
        let filas = filas(app, &app.cajon.buscar);
        renglones(&filas)
            .into_iter()
            .position(|(f, w)| {
                let wt = match (&filas[f], w) {
                    (Fila::Abierto { worktrees, .. }, Some(w)) => Some(&worktrees[w]),
                    _ => None,
                };
                es(&filas[f], wt)
            })
            .expect("el renglón")
    }

    fn del_worktree(app: &App, dir: &Path) -> usize {
        renglon(app, |_, w| w.is_some_and(|w| w.dir == dir))
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(hace(0), "hace un momento");
        assert_eq!(hace(30), "hace un momento");
        assert_eq!(hace(90), "hace 1 min");
        assert_eq!(hace(45 * 60), "hace 45 min");
        assert_eq!(hace(7200), "hace 2 h");
        assert_eq!(hace(86_400), "hace 1 día");
        assert_eq!(hace(3 * 86_400), "hace 3 días");
        assert_eq!(hace(14 * 86_400), "hace 2 sem");
        assert_eq!(hace(60 * 86_400), "hace 2 meses");
        assert_eq!(hace(400 * 86_400), "hace 1 año");
    }

    #[test]
    fn the_drawer_lists_open_all_and_loose() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let (c, d, e) = (repo_id("c"), repo_id("d"), repo_id("e"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("logs", &ProyectoId::Sueltas)], 0);
        let now = ahora();
        app.proyectos.tocar(&a, None, now - 10);
        app.proyectos.tocar(&b, None, now - 20);
        app.proyectos.tocar(&c, None, now - 3 * 86_400);
        app.proyectos.tocar(&d, None, now - 7200);
        app.proyectos.tocar(&e, None, now - 30);
        let _ = app.action(Action::Cajon);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        // Mientras el hilo lee, los abiertos van sin worktrees y bajo cada uno dice «…».
        let sin_leer = vec![
            abierto(&a, vec![]),
            Fila::NuevoWorktree(a.clone()),
            abierto(&b, vec![]),
            Fila::NuevoWorktree(b.clone()),
            Fila::Sueltas(1),
            todo(&e, "hace un momento", true),
            todo(&d, "hace 2 h", true),
            todo(&c, "hace 3 días", true),
        ];
        assert_eq!(de_proyectos(&app), sin_leer);
        let cargando = app
            .lineas()
            .iter()
            .filter(|l| matches!(l, Linea::Cargando))
            .count();
        assert_eq!(cargando, 2);
        // Llegan los worktrees: van bajo su proyecto, el principal primero.
        let de_a = vec![wt("/x/a", "main", true), wt("/x/a-feat-x", "feat/x", false)];
        listos(
            &mut app,
            leidos(&[(&a, de_a.clone()), (&b, vec![wt("/x/b", "main", true)])]),
        );
        let leidas = de_proyectos(&app);
        assert_eq!(leidas[0], abierto(&a, de_a));
        assert_eq!(leidas[2], abierto(&b, vec![wt("/x/b", "main", true)]));
        assert_eq!(leidas[4..], sin_leer[4..]);
        assert!(!app.lineas().iter().any(|l| matches!(l, Linea::Cargando)));
        // Los grupos, en orden y numerados, con cuántos proyectos tiene cada uno: «Sueltas» cuenta en Abiertos.
        assert_eq!(secciones(&app), ["01 ABIERTOS 3", "02 TODOS 3"]);
        // Lo de un pedido anterior se descarta.
        let viejo = app.cajon.pedido - 1;
        let _ = app.update(Message::WorktreesListos(viejo, Leidos::default()));
        assert_eq!(de_proyectos(&app), leidas);
    }

    #[test]
    fn the_drawer_ends_with_open_folder() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        app.en_os(Os::Mac);
        app.proyectos.tocar(&repo_id("b"), None, ahora());
        let _ = app.action(Action::Cajon);
        listos(&mut app, Leidos::default());
        let ultima = |app: &App, q: &str| filas(app, q).last().cloned();
        assert_eq!(ultima(&app, ""), Some(Fila::AbrirCarpeta));
        assert_eq!(filas(&app, "carpeta"), [Fila::AbrirCarpeta]);
        // Sin grupo propio, ni cuenta en los otros.
        assert_eq!(secciones(&app), ["01 ABIERTOS 1", "02 TODOS 1"]);
        assert!(
            crate::panel_proyecto::tests::textos(&app)
                .iter()
                .any(|(t, _)| t == ABRIR)
        );
        // ↑ desde el primero llega a él; Enter cierra el cajón y pide la carpeta.
        let _ = app.update(Message::CajonMover(-1));
        let i = renglon(&app, |f, _| *f == Fila::AbrirCarpeta);
        assert_eq!(app.cajon.chosen, i);
        let task = app.update(Message::CajonElegir(i));
        assert!(!app.cajon_open());
        assert_eq!(task.units(), 1);
        // No tiene «Nombre y cara».
        let _ = app.action(Action::Cajon);
        let _ = app.update(Message::CajonMover(-1));
        assert_eq!(app.proyecto_elegido(), None);
        // En Linux también: el selector es el de zenity o kdialog.
        app.en_os(Os::Linux);
        assert_eq!(filas(&app, "").last(), Some(&Fila::AbrirCarpeta));
    }

    #[test]
    fn removing_a_project_asks_first() {
        let (a, b, c) = (repo_id("a"), repo_id("b"), repo_id("c"));
        let mut app = with_projects(&[("a1", &a)], 0);
        app.en_os(Os::Mac);
        let now = ahora();
        app.proyectos.tocar(&a, None, now - 10);
        app.proyectos.tocar(&b, None, now - 20);
        app.proyectos.tocar(&c, None, now - 30);
        let _ = app.action(Action::Cajon);
        listos(&mut app, Leidos::default());
        app.proyectos_changed = false;
        let esta = |app: &App, id: &ProyectoId| app.proyectos.todos.iter().any(|p| &p.id == id);
        let pregunta = |app: &App| {
            crate::panel_proyecto::tests::textos(app)
                .iter()
                .any(|(t, _)| t == QUITAR)
        };
        // La primera vez pregunta; moverse o buscar lo olvida.
        for olvida in [Message::CajonMover(1), Message::CajonBuscar("b".into())] {
            let _ = app.update(Message::CajonQuitar(b.clone()));
            assert!(esta(&app, &b) && pregunta(&app));
            let _ = app.update(olvida);
            assert!(!pregunta(&app));
        }
        let _ = app.update(Message::CajonBuscar(String::new()));
        // Pedir otro no quita el primero.
        let _ = app.update(Message::CajonQuitar(b.clone()));
        let _ = app.update(Message::CajonQuitar(c.clone()));
        assert!(esta(&app, &b) && esta(&app, &c) && !app.proyectos_changed);
        // Con ⌘D sobre su renglón, dos veces.
        app.cajon.quitar = None;
        app.cajon.chosen = renglon(&app, |f, _| matches!(f, Fila::Todo { id, .. } if *id == c));
        for _ in 0..2 {
            let m = app.cajon_key(&Key::Character("d".into()), Modifiers::LOGO);
            let _ = app.update(m.expect("⌘D"));
        }
        assert!(!esta(&app, &c) && esta(&app, &b) && app.layers.top() == Some(&Layer::Cajon));
        // Uno con pestañas, no: se dice por qué.
        for _ in 0..2 {
            let _ = app.update(Message::CajonQuitar(a.clone()));
        }
        assert!(esta(&app, &a) && !pregunta(&app));
        assert!(
            app.info
                .as_ref()
                .is_some_and(|i| i.text.starts_with("Cierra las pestañas de a "))
        );
    }

    #[test]
    fn the_cross_does_not_open_the_project() {
        crate::palette::tests::space_mono();
        let b = repo_id("b");
        let mut app = with_projects(&[("a1", &repo_id("a"))], 0);
        app.proyectos.tocar(&b, None, ahora());
        let _ = app.action(Action::Cajon);
        listos(&mut app, Leidos::default());
        let _ = app.update(Message::Frame(app.now + LENTO));
        let (_, at) = crate::panel_proyecto::tests::textos_bajo_el_encabezado(&app)
            .into_iter()
            .find(|(t, _)| t == EQUIS)
            .expect("la ×");
        let sobre = iced::Point::new(at.x + at.width / 2.0, at.y + at.height / 2.0);
        // Un clic pregunta y el otro quita; ninguno abre el proyecto, que cerraría el cajón.
        let mut ui = crate::palette::tests::Ui::new(&app);
        ui.click(&mut app, sobre);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(app.cajon.quitar, Some(b.clone()));
        ui.click(&mut app, sobre);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert!(app.proyectos.todos.iter().all(|p| p.id != b));
    }

    #[test]
    fn a_folder_without_git_says_where_it_went() {
        let dir = PathBuf::from("/x/notas");
        let en = |proyecto| Message::Ubicada {
            dir: dir.clone(),
            ubicacion: crate::proyecto::Ubicacion {
                proyecto,
                worktree: None,
            },
            origin: None,
            texto: None,
        };
        let cuantos = |m| con_aviso(dir.clone(), m).len();
        assert_eq!(cuantos(en(repo_id("a"))), 1);
        assert_eq!(cuantos(en(ProyectoId::Sueltas)), 2);
        let mut app = with_projects(&[("a1", &repo_id("a"))], 0);
        let _ = app.update(Message::CarpetaSinGit(dir.clone()));
        let aviso = &app.info.as_ref().expect("el aviso").text;
        assert_eq!(aviso, "/x/notas no tiene git: queda en Sueltas");
    }

    #[test]
    fn search_filters_names_branches_and_paths() {
        let (a, b, c) = (repo_id("a"), repo_id("b"), repo_id("c"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("logs", &ProyectoId::Sueltas)], 0);
        let now = ahora();
        app.proyectos.tocar(&a, None, now - 10);
        app.proyectos.tocar(&b, None, now - 20);
        app.proyectos.tocar(&c, None, now - 30);
        app.proyectos
            .cambiar(&b, Some("Música".into()), None, None, None, None);
        let _ = app.action(Action::Cajon);
        let plan = wt("/x/a-v1-plan-6a", "v1/plan-6a", false);
        let feat = wt("/x/a-feat-z", "feat/z", false);
        let main_b = wt("/x/b", "main", true);
        listos(
            &mut app,
            leidos(&[
                (
                    &a,
                    vec![wt("/x/a", "main", true), plan.clone(), feat.clone()],
                ),
                (&b, vec![main_b.clone()]),
            ]),
        );
        // Por rama: el worktree y nada más.
        assert_eq!(filas(&app, "plan"), [abierto(&a, vec![plan])]);
        assert_eq!(filas(&app, "FEAT/"), [abierto(&a, vec![feat])]);
        // Por nombre, sin mayúsculas ni acentos, y con el acento en NFD: el proyecto con todos sus worktrees.
        for q in ["musica", "MÚSICA", "mu\u{301}sica"] {
            assert_eq!(
                filas(&app, q),
                [
                    abierto(&b, vec![main_b.clone()]),
                    Fila::NuevoWorktree(b.clone())
                ],
                "{q}"
            );
        }
        // Por ruta.
        assert_eq!(filas(&app, "/x/c"), [todo(&c, "hace un momento", true)]);
        assert!(filas(&app, "nada así").is_empty());
        // Lo escrito vuelve a filtrar y elige el primero.
        app.cajon.chosen = 3;
        let _ = app.update(Message::CajonBuscar("plan".into()));
        assert_eq!((app.cajon.buscar.as_str(), app.cajon.chosen), ("plan", 0));
    }

    /// Un proyecto abierto, «b» en «Todos» y dos pestañas sueltas, «logs» y «tmp».
    fn con_sueltas() -> (App, ProyectoId, ProyectoId) {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let s = ProyectoId::Sueltas;
        let mut app = with_projects(&[("a1", &a), ("logs", &s), ("tmp", &s)], 0);
        let now = ahora();
        app.proyectos.tocar(&a, None, now - 10);
        app.proyectos.tocar(&b, None, now - 20);
        let _ = app.action(Action::Cajon);
        (app, a, b)
    }

    #[test]
    fn loose_tabs_are_one_project() {
        let (app, a, b) = con_sueltas();
        // «Sueltas» cierra Abiertos, con cuántas pestañas tiene, y no lista cada una.
        assert_eq!(
            de_proyectos(&app),
            [
                abierto(&a, vec![]),
                Fila::NuevoWorktree(a.clone()),
                Fila::Sueltas(2),
                todo(&b, "hace un momento", true),
            ]
        );
        // Ya no es un grupo aparte.
        assert_eq!(secciones(&app), ["01 ABIERTOS 2", "02 TODOS 1"]);
    }

    #[test]
    fn searching_a_loose_tab_shows_sueltas() {
        let (app, ..) = con_sueltas();
        // Por el nombre de una de sus pestañas, o por el suyo; la cuenta es de todas.
        assert_eq!(filas(&app, "Logs"), [Fila::Sueltas(2)]);
        assert_eq!(filas(&app, "sueltas"), [Fila::Sueltas(2)]);
        assert!(filas(&app, "nada así").is_empty());
    }

    #[test]
    fn choosing_sueltas_goes_there() {
        let (mut app, a, _) = con_sueltas();
        assert_eq!(app.proyecto_activo, a);
        let i = renglon(&app, |f, _| matches!(f, Fila::Sueltas(_)));
        let _ = app.update(Message::CajonElegir(i));
        // Como un clic en su 道 del riel: «Sueltas» es el activo, en su primera pestaña, y el cajón se cierra.
        assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
        assert_eq!(app.active, 1);
        assert_eq!(app.layers.top(), None);
        // ⌘E sobre ella no abre nada: «Sueltas» no tiene «Nombre y cara».
        let _ = app.action(Action::Cajon);
        app.cajon.chosen = renglon(&app, |f, _| matches!(f, Fila::Sueltas(_)));
        assert_eq!(app.proyecto_elegido(), None);
    }

    #[test]
    fn sueltas_says_how_many_tabs() {
        let (mut app, ..) = con_sueltas();
        let v = |app: &App, n| {
            let v = app.valor_sueltas(n);
            (v.texto, v.color, v.punto)
        };
        // Siempre cuántas, en singular con una.
        assert_eq!(v(&app, 2), ("2 pestañas".into(), DIM, false));
        assert_eq!(v(&app, 1), ("1 pestaña".into(), DIM, false));
        assert_eq!(filas(&app, "")[2], Fila::Sueltas(2));
        // Un agente que pide permiso en una suelta no cambia nada; uno que trabaja pone el punto, y la cuenta sigue.
        app.badges.insert(102, ("claude".into(), RunState::Blocked));
        assert_eq!(v(&app, 2), ("2 pestañas".into(), DIM, false));
        app.badges.insert(101, ("claude".into(), RunState::Working));
        assert_eq!(v(&app, 2), ("2 pestañas".into(), DIM, true));
        // Uno que trabaja en un repo no es de «Sueltas».
        app.badges.clear();
        app.badges.insert(100, ("claude".into(), RunState::Working));
        assert!(!v(&app, 2).2);
    }

    #[test]
    fn the_counts_arrive_after_the_list() {
        let app = &mut drawn();
        let tsuba = repo_id("tsuba");
        let todos = vec![
            wt("/x/tsuba", "main", true),
            wt("/x/tsuba-feat-x", "feat/x", false),
        ];
        let feat = Path::new("/x/tsuba-feat-x");
        let ancho = adentro(app).1;
        // Se vuelve a abrir: llega primero la lista, sin cuentas. Los worktrees ya se ven y se eligen.
        let _ = app.action(Action::Cajon);
        let _ = app.action(Action::Cajon);
        assert!(app.cajon.leidos.is_none());
        let lista = leidos(&[(&tsuba, todos.clone())]);
        listos(app, lista.clone());
        let elegido = del_worktree(app, feat);
        let _ = app.update(Message::CajonMover(elegido as i32));
        assert_eq!(app.cajon.chosen, elegido);
        assert_eq!(app.partes_wt(&tsuba, &todos, 1, ancho).1, None);
        // Luego, con el mismo pedido, sus cambios: el valor se llena y el elegido no se mueve.
        let mut con_cuentas = lista;
        con_cuentas.cambios.insert(feat.to_path_buf(), 3);
        listos(app, con_cuentas.clone());
        let valor = app.partes_wt(&tsuba, &todos, 1, ancho).1.map(|v| v.texto);
        assert_eq!(valor.as_deref(), Some("3 cambios"));
        assert_eq!(app.cajon.chosen, elegido);
        assert_eq!(filas(app, "")[0], abierto(&tsuba, todos));
        // Las cuentas de un pedido anterior se descartan.
        let viejo = app.cajon.pedido;
        let _ = app.action(Action::Cajon);
        let _ = app.action(Action::Cajon);
        let _ = app.update(Message::WorktreesListos(viejo, con_cuentas));
        assert!(app.cajon.leidos.is_none());
    }

    #[test]
    fn counting_is_bounded_and_a_failure_only_loses_its_count() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let a = repo_id("a");
        let todos: Vec<Worktree> = (0..12)
            .map(|i| wt(&format!("/x/a-{i}"), &format!("r{i}"), i == 0))
            .collect();
        let lista = leidos(&[(&a, todos.clone())]);
        let (ahora, maximo) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let contadas = contar_con(lista, |dir: &Path| {
            let n = ahora.fetch_add(1, Ordering::SeqCst) + 1;
            maximo.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(15));
            ahora.fetch_sub(1, Ordering::SeqCst);
            match dir.to_str() {
                // git falló en uno, y en otro se cayó su hilo.
                Some("/x/a-3") => None,
                Some("/x/a-7") => panic!("se cae a propósito"),
                _ => Some(dir.to_string_lossy().len() as u32),
            }
        });
        // Nunca más de `A_LA_VEZ` a la vez, con más worktrees que eso.
        assert!(A_LA_VEZ < todos.len());
        let maximo = maximo.into_inner();
        assert!((1..=A_LA_VEZ).contains(&maximo), "{maximo}");
        // La lista queda entera; solo faltan las dos cuentas que no se pudieron.
        assert_eq!(contadas.worktrees[&a], todos);
        assert_eq!(contadas.cambios.len(), 10);
        for i in [3, 7] {
            assert!(
                !contadas
                    .cambios
                    .contains_key(Path::new(&format!("/x/a-{i}")))
            );
        }
    }

    #[test]
    fn the_real_count_comes_from_git_status() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        std::fs::write(root.join("nuevo.txt"), "x").unwrap();
        let id = ProyectoId::Repo(root.clone());
        // `leer` trae la lista sin cuentas; `contar` las agrega.
        let lista = leer(std::slice::from_ref(&id), &[]);
        assert!(lista.cambios.is_empty());
        assert_eq!(lista.worktrees[&id].len(), 1);
        let contadas = contar(lista.clone());
        assert_eq!(contadas.worktrees, lista.worktrees);
        assert_eq!(contadas.cambios.get(&root), Some(&1));
    }

    #[test]
    fn a_worktree_says_where_what_or_how_many() {
        let v = |aqui, estado, cambios| valor_wt(aqui, estado, cambios).map(|v| (v.texto, v.color));
        // «aquí» manda; luego el estado de sus agentes, en su color; si no, cuántos cambios.
        assert_eq!(
            v(true, Some(RunState::Blocked), Some(3)),
            Some(("aquí".into(), DIM))
        );
        assert_eq!(
            v(false, Some(RunState::Blocked), Some(3)),
            Some(("pide permiso".into(), AMBER))
        );
        assert_eq!(v(false, None, Some(3)), Some(("3 cambios".into(), DIM)));
        assert_eq!(v(false, None, Some(0)), Some(("limpio".into(), DIM)));
        assert_eq!(v(false, None, None), None);
        // «trabajando» lleva su punto óxido; el proyecto que espera dice «espera».
        let trabajando = valor_estado(RunState::Working, false);
        assert_eq!(
            (
                trabajando.texto.as_str(),
                trabajando.color,
                trabajando.punto
            ),
            ("trabajando", DIM, true)
        );
        let espera = valor_estado(RunState::Blocked, true);
        assert_eq!((espera.texto.as_str(), espera.color), ("espera", AMBER));
    }

    #[test]
    fn choosing_a_worktree_reuses_its_tab() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let (wx, wy) = (tmp.dir("repo-feat-x"), tmp.dir("repo-feat-y"));
        for (rama, dir) in [("feat/x", &wx), ("feat/y", &wy)] {
            git(
                &root,
                &["worktree", "add", "-q", "-b", rama, dir.to_str().unwrap()],
            );
        }
        let id = ProyectoId::Repo(root.clone());
        let mut app = crate::app::tests::app();
        ready(&mut app);
        let _ = app.update(ubicada(root.clone(), None));
        let _ = app.update(ubicada(wx.clone(), None));
        assert_eq!((app.tabs.len(), app.active), (3, 2));
        // En la principal, que es la activa.
        let _ = app.update(Message::SelectTab(0));
        assert_eq!(app.active, 1);
        let abrir = |app: &mut App| {
            let _ = app.action(Action::Cajon);
            let lista: Vec<ProyectoId> = app.proyectos.todos.iter().map(|p| p.id.clone()).collect();
            listos(app, leer(std::slice::from_ref(&id), &lista));
        };
        abrir(&mut app);
        let Fila::Abierto { worktrees, .. } = &filas(&app, "")[0] else {
            panic!("sin abiertos");
        };
        let dirs: Vec<&Path> = worktrees.iter().map(|w| w.dir.as_path()).collect();
        assert_eq!(dirs, [&root, &wx, &wy]);
        // «aquí» va en el worktree de la pestaña activa.
        assert_eq!(aqui(&app, &id, worktrees), Some(0));
        // Con una pestaña en su carpeta: va a ella.
        let _ = app.update(Message::CajonElegir(del_worktree(&app, &wx)));
        assert_eq!((app.tabs.len(), app.active), (3, 2));
        assert_eq!(app.layers.top(), None, "elegir cierra el cajón");
        let worktrees = app.cajon.leidos.as_ref().unwrap().worktrees[&id].clone();
        assert_eq!(aqui(&app, &id, &worktrees), Some(1));
        // Sin pestaña: la abre ahí, ubicándola en un hilo.
        abrir(&mut app);
        let i = del_worktree(&app, &wy);
        let ubicar = app.cajon_elegir(i);
        assert_eq!(ubicar.units(), 1);
        assert_eq!(app.tabs.len(), 3);
        let _ = app.update(ubicada(wy.clone(), None));
        assert_eq!(app.tabs.len(), 4);
        let tab = &app.tabs[app.active];
        assert_eq!(tab.proyecto, id);
        assert_eq!(app.label_of(tab), "feat/y");
        assert_eq!(app.cwd_of(tab.focus).as_deref(), Some(wy.as_path()));
    }

    /// El y de arriba de la línea `k` del cajón y su alto, con todas sus líneas a la vista.
    fn caja_de(app: &App, k: usize) -> (f32, f32) {
        let at = app.cajon_rect();
        let (filas, renglones, lineas) = app.armado();
        let altos: Vec<f32> = lineas.iter().map(|l| alto(l, &filas, &renglones)).collect();
        let y = at.y + 1.0 + PAD_TOP + FIELD_H + altos[..k].iter().sum::<f32>();
        (y, altos[k])
    }

    /// Lo de adentro de la hoja, a lo ancho: dónde empieza y cuánto mide.
    fn adentro(app: &App) -> (f32, f32) {
        let at = app.cajon_rect();
        (at.x + 1.0 + PAD_X, contenido_w(at.w))
    }

    /// El canal más alto entre los px de la línea `k` del cajón: cuánta tinta lleva.
    fn brightest(app: &App, pixels: &[u8], k: usize) -> u8 {
        let (y0, h) = caja_de(app, k);
        let (x0, w) = adentro(app);
        let mut max = 0;
        for y in y0 as usize..(y0 + h) as usize {
            for x in x0 as usize..(x0 + w) as usize {
                max = max.max(
                    *px(pixels, app.window.width, x as f32, y as f32)
                        .iter()
                        .max()
                        .unwrap(),
                );
            }
        }
        max
    }

    /// La línea del renglón `r` entre las que se ven.
    fn linea_de(app: &App, r: usize) -> usize {
        app.lineas()
            .iter()
            .position(|l| matches!(l, Linea::Renglon(k) if *k == r))
            .expect("la línea")
    }

    #[test]
    fn a_missing_project_is_shown_dimmed() {
        crate::palette::tests::space_mono();
        let tmp = TempDir::new();
        let (vivo, borrado) = (tmp.dir("vivo"), tmp.dir("borrado"));
        std::fs::remove_dir(&borrado).unwrap();
        let (vivo, borrado) = (ProyectoId::Repo(vivo), ProyectoId::Repo(borrado.clone()));
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        let now = ahora();
        app.proyectos.tocar(&vivo, None, now - 60);
        app.proyectos.tocar(&borrado, None, now - 120);
        let _ = app.action(Action::Cajon);
        // Hasta que el hilo lo sabe, se toma por existente.
        assert_eq!(
            de_proyectos(&app)[2..],
            [
                todo(&vivo, "hace 1 min", true),
                todo(&borrado, "hace 2 min", true)
            ]
        );
        let lista: Vec<ProyectoId> = app.proyectos.todos.iter().map(|p| p.id.clone()).collect();
        listos(&mut app, leer(&[], &lista));
        assert_eq!(
            de_proyectos(&app)[2..],
            [
                todo(&vivo, "hace 1 min", true),
                todo(&borrado, "hace 2 min", false)
            ]
        );
        // Se ve atenuado: menos tinta que el que sí está.
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), Size::new(app.window.width, app.window.height));
        let (r_vivo, r_borrado) = (
            renglon(&app, |f, _| *f == todo(&vivo, "hace 1 min", true)),
            renglon(&app, |f, _| matches!(f, Fila::Todo { existe: false, .. })),
        );
        let (claro, tenue) = (
            brightest(&app, &pixels, linea_de(&app, r_vivo)),
            brightest(&app, &pixels, linea_de(&app, r_borrado)),
        );
        assert!(tenue + 30 < claro, "{tenue} contra {claro}");
        // Elegirlo: el aviso en el pie, y nada más.
        let ProyectoId::Repo(ruta) = &borrado else {
            unreachable!()
        };
        let task = app.cajon_elegir(r_borrado);
        assert_eq!(task.units(), 0);
        assert_eq!(
            app.info.as_ref().map(|i| i.text.as_str()),
            Some(format!("Ya no está: {}", ruta.display()).as_str())
        );
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(app.tabs.len(), 1);
    }

    #[test]
    fn a_new_worktree_opens_a_tab() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let id = ProyectoId::Repo(root.clone());
        let mut app = crate::app::tests::app();
        ready(&mut app);
        let _ = app.update(ubicada(root.clone(), None));
        assert_eq!(app.tabs.len(), 2);
        let _ = app.action(Action::Cajon);
        // «+ nuevo worktree» se vuelve el campo «Rama».
        let nuevo = renglon(&app, |f, _| *f == Fila::NuevoWorktree(id.clone()));
        let foco = app.cajon_elegir(nuevo);
        assert_eq!(foco.units(), 1, "el foco al campo");
        assert_eq!(app.cajon.rama, Some((id.clone(), String::new())));
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        let _ = app.update(Message::CajonRama("feat/y".into()));
        assert_eq!(app.cajon.rama, Some((id.clone(), "feat/y".into())));
        // Enter: se crea en un hilo y el cajón se cierra.
        let crear = app.nuevo_worktree(id.clone(), "feat/y".into());
        assert_eq!(crear.units(), 1);
        assert_eq!(app.layers.top(), None);
        assert_eq!(app.tabs.len(), 2);
        // Lo que vuelve del hilo abre la pestaña ahí, en el mismo proyecto.
        let _ = app.update(creado(root.clone(), "feat/y".into()));
        assert_eq!(app.tabs.len(), 3);
        let tab = &app.tabs[app.active];
        let dir = carpeta_nueva(&root, "feat/y");
        assert_eq!(dir, tmp.dir("repo-feat-y"));
        assert_eq!(tab.proyecto, id);
        assert_eq!(app.label_of(tab), "feat/y");
        assert_eq!(app.cwd_of(tab.focus).as_deref(), Some(dir.as_path()));
        // El error de git va al pie, y no se abre nada.
        let _ = app.update(creado(root.clone(), "-x".into()));
        assert_eq!(app.tabs.len(), 3);
        let info = app
            .info
            .as_ref()
            .map(|i| i.text.clone())
            .unwrap_or_default();
        assert!(info.starts_with("no se pudo crear el worktree: "), "{info}");
    }

    /// Una pulsación con `modifiers`.
    fn press(key: Key, code: Code, modifiers: Modifiers) -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    /// Teclea `c` con `modifiers` y los suelta.
    fn chord(app: &mut App, c: &str, code: Code, modifiers: Modifiers) {
        let _ = app.update(press(Key::Character(c.into()), code, modifiers));
        let _ = app.update(Message::Key(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
    }

    fn named(app: &mut App, key: Named, code: Code) {
        let _ = app.update(press(Key::Named(key), code, Modifiers::empty()));
    }

    #[test]
    fn the_drawer_keys_open_it() {
        let ch = |s: &str| Key::Character(s.into());
        let resolve = |b: &mut Bindings, k: &str, m: Modifiers| b.resolve(&ch(k), &ch(k), m, false);
        let (cmd, ctrl, alt, shift) = (
            Modifiers::LOGO,
            Modifiers::CTRL,
            Modifiers::ALT,
            Modifiers::SHIFT,
        );
        let cajon = Resolved::Action(Action::Cajon);
        let worktrees = Resolved::Action(Action::Worktrees);
        let mut mac = Bindings::new(Os::Mac);
        assert_eq!(resolve(&mut mac, "p", cmd), cajon);
        assert_eq!(resolve(&mut mac, "w", ctrl | cmd), worktrees);
        let mut linux = Bindings::new(Os::Linux);
        assert_eq!(resolve(&mut linux, "o", ctrl | shift), cajon);
        assert_eq!(resolve(&mut linux, "w", ctrl | alt), worktrees);
        // Buscar sigue en Ctrl+Shift+P; Ctrl+Alt+I y Ctrl+Alt+P son de GitHub (plan 7).
        assert_eq!(
            resolve(&mut linux, "p", ctrl | shift),
            Resolved::Action(Action::Find)
        );
        assert_eq!(
            resolve(&mut linux, "p", ctrl | alt),
            Resolved::Action(Action::GithubPrs)
        );
        assert_eq!(
            resolve(&mut linux, "i", ctrl | alt),
            Resolved::Action(Action::GithubIssues)
        );
        // El líder y `p`, en las dos.
        for os in [Os::Mac, Os::Linux] {
            let mut b = Bindings::new(os);
            assert_eq!(resolve(&mut b, "a", alt), Resolved::Swallow, "{os:?}");
            assert_eq!(resolve(&mut b, "p", Modifiers::empty()), cajon, "{os:?}");
        }

        // En la app: ⌘P lo abre con el más reciente arriba, y lo cierra.
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 1);
        app.en_os(Os::Mac);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        chord(&mut app, "p", Code::KeyP, cmd);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(filas(&app, "")[0], abierto(&a, vec![]));
        chord(&mut app, "p", Code::KeyP, cmd);
        assert_eq!(app.layers.top(), None);
        // «Worktrees del proyecto»: el activo, B, arriba.
        chord(&mut app, "w", Code::KeyW, ctrl | cmd);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(filas(&app, "")[0], abierto(&b, vec![]));
        // ↑ y ↓ eligen, dando la vuelta.
        let n = renglones(&filas(&app, "")).len();
        named(&mut app, Named::ArrowDown, Code::ArrowDown);
        assert_eq!(app.cajon.chosen, 1);
        named(&mut app, Named::ArrowUp, Code::ArrowUp);
        named(&mut app, Named::ArrowUp, Code::ArrowUp);
        assert_eq!(app.cajon.chosen, n - 1);
        // Enter elige: arriba de «+ abrir carpeta…» está «+ nuevo worktree» de A, que se vuelve campo.
        named(&mut app, Named::ArrowUp, Code::ArrowUp);
        named(&mut app, Named::Enter, Code::Enter);
        assert_eq!(app.cajon.rama, Some((a.clone(), String::new())));
        // ↓ deja el campo y devuelve el foco al de buscar.
        let foco = app.cajon_mover(1);
        assert_eq!(
            (foco.units(), app.cajon.rama.is_none(), app.cajon.chosen),
            (1, true, n - 1)
        );
        // Esc lo cierra.
        named(&mut app, Named::Escape, Code::Escape);
        assert_eq!(app.layers.top(), None);
        // El conteo «+N» del riel lo abre; con el cajón arriba, no lo cierra.
        let _ = app.update(Message::AbrirCajon);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        let _ = app.update(Message::AbrirCajon);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        // En Linux, con su tecla.
        app.layers.close(app.now);
        app.en_os(Os::Linux);
        chord(&mut app, "o", Code::KeyO, ctrl | shift);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
    }

    #[test]
    fn the_drawer_lists_the_tabs_of_each_project() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let s = ProyectoId::Sueltas;
        let mut app = with_projects(&[("uno", &a), ("dos", &b), ("tres", &b), ("logs", &s)], 0);
        app.cajon_pestanas = true;
        let _ = app.action(Action::Cajon);
        let serie = |app: &App, i: usize| Fila::Pestana(app.tabs[i].serie);
        let todas = filas(&app, "");
        // Cada proyecto con las suyas, y «Sueltas»; sin worktrees ni «+ nuevo worktree», ni «…» mientras se lee.
        assert!(!todas.iter().any(|f| matches!(f, Fila::NuevoWorktree(_))));
        assert!(!app.lineas().iter().any(|l| matches!(l, Linea::Cargando)));
        let tras = |id: &ProyectoId| {
            let i = todas
                .iter()
                .position(|f| *f == abierto(id, vec![]))
                .unwrap();
            todas[i + 1..]
                .iter()
                .take_while(|f| matches!(f, Fila::Pestana(_)))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(tras(&a), [serie(&app, 0)]);
        assert_eq!(tras(&b), [serie(&app, 1), serie(&app, 2)]);
        assert!(
            todas
                .windows(2)
                .any(|f| f == [Fila::Sueltas(1), serie(&app, 3)])
        );
        assert_eq!(secciones(&app)[0], "01 ABIERTOS 3");
        // Al buscar una pestaña sale con su proyecto, y ya está elegida: Enter va a ella.
        let _ = app.update(Message::CajonBuscarPegado("tres".into()));
        assert_eq!(filas(&app, "tres"), [abierto(&b, vec![]), serie(&app, 2)]);
        assert_eq!(app.cajon.chosen, 1);
        named(&mut app, Named::Enter, Code::Enter);
        assert_eq!((app.active, &app.proyecto_activo), (2, &b));
        assert_eq!(app.layers.top(), None);
        // Una suelta, igual.
        let _ = app.action(Action::Cajon);
        let _ = app.update(Message::CajonBuscarPegado("logs".into()));
        assert_eq!(app.cajon.chosen, 1);
        named(&mut app, Named::Enter, Code::Enter);
        assert_eq!((app.active, &app.proyecto_activo), (3, &s));
        // «Worktrees del proyecto» sigue con los worktrees.
        let _ = app.action(Action::Worktrees);
        assert!(!app.cajon.pestanas);
        assert!(
            !filas(&app, "")
                .iter()
                .any(|f| matches!(f, Fila::Pestana(_)))
        );
    }

    /// Una letra sin modificadores, como llega del teclado: con ⇧, `modified` es otra.
    fn vim(app: &mut App, ui: &mut Ui, key: &str, modified: &str) {
        let m = if key == modified {
            Modifiers::empty()
        } else {
            Modifiers::SHIFT
        };
        let ch = |s: &str| Key::Character(s.into());
        let t = app.now;
        let task = app.update(tecla(ch(key), ch(modified), Some(modified), m));
        let _ = app.update(Message::Frame(t));
        ui.hace(app, task);
    }

    #[test]
    fn vim_mode_moves_with_letters_and_searches_with_i() {
        crate::palette::tests::space_mono();
        let mut app = drawn();
        app.reducir = true;
        app.layers.close(app.now);
        app.cajon_vim = true;
        let _ = app.action(Action::Cajon);
        let mut ui = Ui::new(&app);
        ahora_mismo(&mut ui, &mut app);
        let n = renglones(&filas(&app, "")).len();
        assert!(app.cajon.vista && n > 2);
        assert!(!ui.focused(&app, CAMPO));
        // j y k mueven, dando la vuelta; G y g, al último y al primero. Nada se escribe.
        for (key, modified, en) in [
            ("j", "j", 1),
            ("k", "k", 0),
            ("k", "k", n - 1),
            ("g", "g", 0),
            ("g", "G", n - 1),
            ("g", "g", 0),
            ("x", "x", 0),
        ] {
            vim(&mut app, &mut ui, key, modified);
            assert_eq!(
                (app.cajon.chosen, app.cajon.buscar.as_str()),
                (en, ""),
                "{modified}"
            );
        }
        // «:i» pasa a buscar, sin escribirse, y ahí las letras escriben.
        vim(&mut app, &mut ui, ".", ":");
        assert!(app.cajon.vista);
        vim(&mut app, &mut ui, "i", "i");
        assert!(!app.cajon.vista && app.cajon.buscar.is_empty());
        assert!(ui.focused(&app, CAMPO));
        let _ = app.update(Message::CajonBuscarPegado("ts".into()));
        let _ = app.update(Message::CajonMover(1));
        // Esc, que se queda el campo, vuelve a la vista con lo buscado y el mismo renglón.
        let task = app.update(Message::Escape);
        ui.hace(&app, task);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert!(app.cajon.vista && !ui.focused(&app, CAMPO));
        assert_eq!((app.cajon.buscar.as_str(), app.cajon.chosen), ("ts", 1));
        // «/», en ⇧7, también busca.
        vim(&mut app, &mut ui, "7", "/");
        assert!(ui.focused(&app, CAMPO));
        let _ = app.update(Message::CajonBuscarPegado(String::new()));
        let _ = app.update(Message::Escape);
        // l elige: «+ nuevo worktree» se vuelve campo, y Esc lo deja sin cerrar el cajón.
        app.cajon.chosen = renglon(&app, |f, _| matches!(f, Fila::NuevoWorktree(_)));
        vim(&mut app, &mut ui, "l", "l");
        assert!(rama(&app).is_some() && ui.focused(&app, RAMA));
        let _ = app.update(Message::Escape);
        assert!(rama(&app).is_none() && app.cajon.vista);
        // En la vista, Esc cierra.
        let _ = app.update(Message::Escape);
        assert_eq!(app.layers.top(), None);
    }

    /// Tab (⇧Tab con `atras`) en la principal, como llega del teclado, y lo que pide sobre la interfaz. El reloj de la
    /// app vuelve a donde estaba: la tecla lo pone en `Instant::now()`, cuando el cajón apenas empezaba a verse.
    fn tab(app: &mut App, ui: &mut Ui, atras: bool) {
        let m = if atras {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
        let t = app.now;
        let task = app.update(press(Key::Named(Named::Tab), Code::Tab, m));
        let _ = app.update(Message::Frame(t));
        ui.hace(app, task);
    }

    /// El cajón se cierra con el reloj de la app (`Message::CloseLayer` lo pondría en `Instant::now()`, y se iría desde
    /// casi no verse), y un cuadro a un cuarto de su fundido.
    fn a_medio_irse(app: &mut App, ui: &mut Ui) {
        app.layers.close(app.now);
        let _ = app.update(Message::Frame(app.now + LENTO / 4));
        ahora_mismo(ui, app);
    }

    /// Un cuadro en el instante de la app, y lo que pide.
    fn ahora_mismo(ui: &mut Ui, app: &mut App) -> RedrawRequest {
        let t = app.now;
        ui.cuadro(app, t)
    }

    /// Cuántos enfocables hay en `capa` y cuál tiene el foco.
    fn en_la_capa(ui: &mut Ui, app: &App, capa: &Layer) -> Count {
        let id = capa.foco_id().expect("con id");
        match ui.run(app, &mut scope(id, count())) {
            Outcome::Some(c) => c,
            _ => Count::default(),
        }
    }

    /// El cajón de `drawn`, sin subir ni bajar al irse (solo se funde), con el foco en su campo como al abrirlo, y
    /// luego Tab: el primer renglón, el elegido, tiene el foco.
    fn en_el_primer_renglon() -> (App, Ui) {
        crate::palette::tests::space_mono();
        let mut app = drawn();
        app.reducir = true;
        let mut ui = Ui::new(&app);
        ahora_mismo(&mut ui, &mut app);
        ui.hace(&app, iced::widget::operation::focus(CAMPO));
        tab(&mut app, &mut ui, false);
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(1));
        // El anillo no pide cuadros: en reposo, nada.
        assert_eq!(ahora_mismo(&mut ui, &mut app), RedrawRequest::Wait);
        (app, ui)
    }

    /// Lo que tiene la columna del anillo del primer renglón (a 3 px de su orilla izquierda) y la del hueco (a 2), a
    /// media altura.
    fn anillo_y_hueco(app: &App, ui: &mut Ui) -> ([u8; 3], [u8; 3]) {
        let (y, h) = caja_de(app, linea_de(app, 0));
        let x = adentro(app).0;
        let p = ui.pixeles(app);
        let en = |dx: f32| px(&p, app.window.width, x - dx, y + h / 2.0);
        (en(3.0), en(2.0))
    }

    fn luz(p: [u8; 3]) -> u32 {
        p.iter().map(|&c| u32::from(c)).sum()
    }

    #[test]
    fn tab_leaves_the_drawer_field() {
        // El campo no se queda con Tab (`text_input` no tiene rama para él): llega como tecla y no como `from_field`.
        let (mut app, mut ui) = en_el_primer_renglon();
        assert!(!ui.focused(&app, CAMPO));
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(1));
        // ⇧Tab vuelve al campo.
        tab(&mut app, &mut ui, true);
        assert!(ui.focused(&app, CAMPO));
        // Si llegara de un campo, igual: Tab va antes que esa regla.
        let hechas = crate::ajustes::tests::acciones(app.key(&tecla_tab(), true));
        assert!(
            hechas
                .iter()
                .any(|h| matches!(h, iced_runtime::Action::Widget(_))),
            "Tab recorre"
        );
    }

    fn tecla_tab() -> keyboard::Event {
        let Message::Key(ev) = press(Key::Named(Named::Tab), Code::Tab, Modifiers::empty()) else {
            unreachable!()
        };
        ev
    }

    #[test]
    fn a_leaving_layer_gives_up_the_focus() {
        let (mut app, mut ui) = en_el_primer_renglon();
        let (entero, hueco) = anillo_y_hueco(&app, &mut ui);
        assert!(luz(entero) > luz(hueco) + 300, "{entero:?} {hueco:?}");
        // Se cierra con el foco en el renglón: mientras se funde, ya no se recorre, y el anillo se funde con él.
        a_medio_irse(&mut app, &mut ui);
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).total, 0);
        let alpha = app.layers.alpha(&Layer::Cajon, app.now);
        assert!(0.0 < alpha && alpha < 1.0, "{alpha}");
        let (medio, hueco) = anillo_y_hueco(&app, &mut ui);
        assert!(
            luz(hueco) < luz(medio) && luz(medio) < luz(entero),
            "{medio:?} {hueco:?} {entero:?}"
        );
        // Sin capa arriba, el siguiente Tab va a la shell, no al cajón que se va.
        let hechas = crate::ajustes::tests::acciones(app.update(Message::Key(tecla_tab())));
        assert!(hechas.is_empty(), "{}", hechas.len());

        // Si la que llega es otra hoja («Nombre y cara», con ⌘E), Tab recorre la nueva. Con el reloj de la app, como
        // `a_medio_irse`.
        let (mut app, mut ui) = en_el_primer_renglon();
        let _ = app.editar_proyecto(repo_id("tsuba"));
        assert_eq!(app.layers.top(), Some(&Layer::NombreYCara));
        let _ = app.update(Message::Frame(app.now + LENTO / 4));
        ahora_mismo(&mut ui, &mut app);
        assert!(app.layers.alpha(&Layer::Cajon, app.now) > 0.0);
        tab(&mut app, &mut ui, false);
        assert_eq!(
            en_la_capa(&mut ui, &app, &Layer::NombreYCara).focused,
            Some(0)
        );
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).total, 0);
    }

    #[test]
    fn a_reopened_layer_starts_without_focus() {
        // Vuelve antes de terminar de irse, sobre el mismo árbol: nace sin foco y sin anillo.
        let (mut app, mut ui) = en_el_primer_renglon();
        a_medio_irse(&mut app, &mut ui);
        app.layers.open(Layer::Cajon, app.now);
        let _ = app.update(Message::Frame(app.now + LENTO));
        // El primer cuadro le quita el foco que traía (F6), y pide uno para dibujarlo sin anillo. Después, en reposo, nada.
        ahora_mismo(&mut ui, &mut app);
        assert_eq!(ahora_mismo(&mut ui, &mut app), RedrawRequest::Wait);
        let c = en_la_capa(&mut ui, &app, &Layer::Cajon);
        assert!(c.total > 1, "{c:?}");
        assert_eq!(c.focused, None);
        let (anillo, hueco) = anillo_y_hueco(&app, &mut ui);
        assert_eq!(anillo, hueco);
    }

    #[test]
    fn a_letter_on_a_row_goes_back_to_the_field() {
        // Con el foco en un renglón, lo que se escribe vuelve al campo y se escribe ahí, como en Spotlight.
        let con = |c: &str, modifiers| {
            Message::Key(keyboard::Event::KeyPressed {
                key: Key::Character(c.into()),
                modified_key: Key::Character(c.into()),
                physical_key: Physical::Code(Code::KeyK),
                location: Location::Standard,
                modifiers,
                text: Some(c.into()),
                repeat: false,
            })
        };
        let letra = |c| con(c, Modifiers::empty());
        let (mut app, mut ui) = en_el_primer_renglon();
        let task = app.update(letra("k"));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "k");
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(0));
        // Con el campo «Rama» abierto, a él.
        let _ = app.update(Message::CajonBuscar(String::new()));
        let nuevo = renglon(&app, |f, _| matches!(f, Fila::NuevoWorktree(_)));
        let _ = app.update(Message::CajonElegir(nuevo));
        assert!(app.cajon.rama.is_some());
        ui.hace(&app, iced::widget::operation::focus(RAMA));
        tab(&mut app, &mut ui, false);
        assert!(!ui.focused(&app, RAMA));
        let task = app.update(letra("x"));
        ui.hace(&app, task);
        assert!(ui.focused(&app, RAMA));
        assert_eq!(app.cajon.rama.as_ref().map(|(_, r)| r.as_str()), Some("x"));
        // Con ⌃ no escribe.
        let _ = app.update(con("j", Modifiers::CTRL));
        assert_eq!(app.cajon.rama.as_ref().map(|(_, r)| r.as_str()), Some("x"));
    }

    /// Una tecla con `modified_key` aparte, como la manda iced en la Mac (`key` sin modificadores).
    fn tecla(key: Key, modified_key: Key, text: Option<&str>, modifiers: Modifiers) -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key: Physical::Code(Code::KeyK),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        })
    }

    /// El cajón con «ts» en el campo y el foco en el primer renglón, por Tab.
    fn con_ts_en_un_renglon() -> (App, Ui) {
        let (mut app, mut ui) = en_el_primer_renglon();
        let _ = app.update(Message::CajonBuscarPegado("ts".into()));
        ahora_mismo(&mut ui, &mut app);
        ui.hace(&app, iced::widget::operation::focus(CAMPO));
        tab(&mut app, &mut ui, false);
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(1));
        (app, ui)
    }

    /// El campo «Rama» abierto con `rama`, y el foco en el renglón de después, por Tab.
    fn con_la_rama_en_un_renglon(app: &mut App, ui: &mut Ui, rama: &str) {
        let _ = app.update(Message::CajonBuscarPegado(String::new()));
        let nuevo = renglon(app, |f, _| matches!(f, Fila::NuevoWorktree(_)));
        let _ = app.update(Message::CajonElegir(nuevo));
        let _ = app.update(Message::CajonRamaPegada(rama.into()));
        ahora_mismo(ui, app);
        ui.hace(app, iced::widget::operation::focus(RAMA));
        tab(app, ui, false);
        assert!(!ui.focused(app, RAMA));
    }

    fn rama(app: &App) -> Option<&str> {
        app.cajon.rama.as_ref().map(|(_, r)| r.as_str())
    }

    #[test]
    fn what_does_not_write_leaves_the_focus_on_the_row() {
        // ⌘ con una letra, una tecla sin texto: ni vuelven al campo ni cambian lo que se busca.
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let k = || Key::Character("y".into());
        for m in [
            tecla(k(), k(), Some("y"), Modifiers::LOGO),
            tecla(k(), k(), Some("y"), Modifiers::CTRL),
            tecla(
                Key::Named(Named::F5),
                Key::Named(Named::F5),
                None,
                Modifiers::empty(),
            ),
        ] {
            let task = app.update(m);
            ui.hace(&app, task);
            assert!(!ui.focused(&app, CAMPO));
            assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(1));
            assert_eq!(app.cajon.buscar, "ts");
        }
    }

    #[test]
    fn backspace_on_a_row_erases_in_the_field() {
        // Como en Spotlight: ⌫ vuelve al campo y borra ahí la última letra.
        let atras = || Key::Named(Named::Backspace);
        let borra = || tecla(atras(), atras(), Some("\u{7f}"), Modifiers::empty());
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let task = app.update(borra());
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "t");
        // Con el campo «Rama» abierto, en él.
        con_la_rama_en_un_renglon(&mut app, &mut ui, "xy");
        let task = app.update(borra());
        ui.hace(&app, task);
        assert!(ui.focused(&app, RAMA));
        assert_eq!(rama(&app), Some("x"));
        // Con ⌘, no: no es del cajón.
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let task = app.update(tecla(atras(), atras(), None, Modifiers::LOGO));
        ui.hace(&app, task);
        assert!(!ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "ts");
    }

    #[test]
    fn a_dead_key_on_a_row_goes_back_to_the_field() {
        // «´» en un teclado latinoamericano, sin un campo enfocado (sin IME): winit la da sin texto y como
        // `Key::Dead('´')` (`get_logical_key_char`), que iced vuelve `Unidentified`; su `key`, sin modificadores, es el
        // acento. Solo devuelve el foco, sin escribir, para que la letra que sigue llegue al campo.
        let muerta = || {
            tecla(
                Key::Character("´".into()),
                Key::Unidentified,
                None,
                Modifiers::empty(),
            )
        };
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let task = app.update(muerta());
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "ts");
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(0));
        // Una letra ya compuesta («é»), como texto: se escribe.
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let e = || Key::Character("e".into());
        let task = app.update(tecla(
            e(),
            Key::Character("é".into()),
            Some("é"),
            Modifiers::empty(),
        ));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "tsé");
        // Con el campo «Rama» abierto, a él.
        con_la_rama_en_un_renglon(&mut app, &mut ui, "x");
        let task = app.update(muerta());
        ui.hace(&app, task);
        assert!(ui.focused(&app, RAMA));
        assert_eq!(rama(&app), Some("x"));
    }

    #[test]
    fn paste_on_a_row_goes_to_the_field() {
        let pegar = |app: &App| {
            let (c, m) = match app.os {
                Os::Mac => (Key::Character("v".into()), Modifiers::LOGO),
                Os::Linux => (
                    Key::Character("V".into()),
                    Modifiers::CTRL | Modifiers::SHIFT,
                ),
            };
            keyboard::Event::KeyPressed {
                key: c.clone(),
                modified_key: c,
                physical_key: Physical::Code(Code::KeyV),
                location: Location::Standard,
                modifiers: m,
                text: None,
                repeat: false,
            }
        };
        let lee = |hechas: &[iced_runtime::Action<Message>]| {
            hechas
                .iter()
                .any(|h| matches!(h, iced_runtime::Action::Clipboard(_)))
        };
        let (mut app, mut ui) = con_ts_en_un_renglon();
        // Con el foco en el campo, ya pegó él: la app no lee nada.
        assert!(!lee(&crate::ajustes::tests::acciones(
            app.key(&pegar(&app), true)
        )));
        // Con el foco en un renglón, lee lo copiado, y lo pone al final del campo.
        assert!(lee(&crate::ajustes::tests::acciones(
            app.update(Message::Key(pegar(&app)))
        )));
        let task = app.update(Message::CajonPegado(Some("uba".into())));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "tsuba");
        // Sin nada copiado, igual vuelve al campo.
        ui.hace(&app, iced::widget::operation::focus(CAMPO));
        tab(&mut app, &mut ui, false);
        let task = app.update(Message::CajonPegado(None));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "tsuba");
        // Con el campo «Rama» abierto, a él.
        con_la_rama_en_un_renglon(&mut app, &mut ui, "x");
        let task = app.update(Message::CajonPegado(Some("yz".into())));
        ui.hace(&app, task);
        assert!(ui.focused(&app, RAMA));
        assert_eq!(rama(&app), Some("xyz"));
    }

    #[test]
    fn arrows_give_the_focus_back_to_the_field() {
        // ↓ mueve la pastilla, no el foco (D2): el anillo de Tab se quedaría en un renglón que ya no es el elegido
        // (F11).
        let (mut app, mut ui) = en_el_primer_renglon();
        let antes = app.cajon.chosen;
        let abajo = || Key::Named(Named::ArrowDown);
        let task = app.update(tecla(abajo(), abajo(), None, Modifiers::empty()));
        ui.hace(&app, task);
        assert_ne!(app.cajon.chosen, antes);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(en_la_capa(&mut ui, &app, &Layer::Cajon).focused, Some(0));
        let (anillo, hueco) = anillo_y_hueco(&app, &mut ui);
        assert_eq!(anillo, hueco);
        // En reposo: solo el parpadeo del cursor del campo, ningún cuadro seguido.
        assert!(matches!(
            ahora_mismo(&mut ui, &mut app),
            RedrawRequest::At(_)
        ));
    }

    #[test]
    fn arrows_leave_the_cursor_where_it_was() {
        // Con el foco ya en el campo, ↓ no se lo vuelve a dar: le movería el cursor al final.
        let (mut app, mut ui) = con_ts_en_un_renglon();
        ui.hace(&app, operation::focus(CAMPO));
        ui.hace(&app, operation::move_cursor_to_front(CAMPO));
        let abajo = || Key::Named(Named::ArrowDown);
        let tecla_de = |key: Key, text: Option<&str>| keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::KeyK),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        };
        let antes = app.cajon.chosen;
        ui.teclea(&mut app, tecla_de(abajo(), None));
        assert_ne!(app.cajon.chosen, antes);
        assert!(ui.focused(&app, CAMPO));
        ui.teclea(&mut app, tecla_de(Key::Character("x".into()), Some("x")));
        assert_eq!(app.cajon.buscar, "xts");
    }

    #[test]
    fn paste_on_a_row_drops_line_breaks_and_tabs() {
        // Como el campo (iced quita lo de control al pegar): de varias líneas queda una sola.
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let task = app.update(Message::CajonPegado(Some("u\nb\ta\r".into())));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "tsuba");
        con_la_rama_en_un_renglon(&mut app, &mut ui, "x");
        let task = app.update(Message::CajonPegado(Some("y\nz".into())));
        ui.hace(&app, task);
        assert_eq!(rama(&app), Some("xyz"));
    }

    #[test]
    fn with_command_the_drawer_does_not_write() {
        // En la Mac, ⌘ sin atajo se descarta antes de llegar aquí (`Bindings::resolve`): se prueba la guarda directo.
        let (mut app, _ui) = con_ts_en_un_renglon();
        let y = || Key::Character("y".into());
        let atras = || Key::Named(Named::Backspace);
        for m in [
            tecla(y(), y(), Some("y"), Modifiers::LOGO),
            tecla(atras(), atras(), None, Modifiers::LOGO),
            tecla(atras(), atras(), None, Modifiers::LOGO | Modifiers::ALT),
        ] {
            let Message::Key(ev) = m else { unreachable!() };
            assert!(app.cajon_escribe(&ev).is_none());
            assert_eq!(app.cajon.buscar, "ts");
        }
    }

    #[test]
    fn word_backspace_on_a_row_erases_a_word() {
        // Como el campo: ⌥⌫ (Ctrl+⌫ en Linux) borra la última palabra, no la última letra.
        let atras = || Key::Named(Named::Backspace);
        let salto = |app: &App| match app.os {
            Os::Mac => Modifiers::ALT,
            Os::Linux => Modifiers::CTRL,
        };
        let (mut app, mut ui) = con_ts_en_un_renglon();
        let task = app.update(tecla(atras(), atras(), None, salto(&app)));
        ui.hace(&app, task);
        assert!(ui.focused(&app, CAMPO));
        assert_eq!(app.cajon.buscar, "");
        // Con el campo «Rama» abierto, en él (en otro cajón: el ⌥ de antes se queda en `modifiers` y no deja elegir).
        let (mut app, mut ui) = con_ts_en_un_renglon();
        con_la_rama_en_un_renglon(&mut app, &mut ui, "fix/foco");
        let task = app.update(tecla(atras(), atras(), None, salto(&app)));
        ui.hace(&app, task);
        assert!(ui.focused(&app, RAMA));
        assert_eq!(rama(&app), Some("fix/"));
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` tiene un canal de más de 60: texto o una línea marcada, no la hoja.
    fn inked(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                px(pixels, width, col as f32, row as f32)
                    .iter()
                    .any(|&c| c > 60)
            })
        })
    }

    /// El cajón de la prueba de dibujo: dos proyectos abiertos (tsuba con un worktree de tres cambios), una suelta y
    /// uno en «Todos», con las caras genéricas.
    fn drawn() -> App {
        let (tsuba, kiosko) = (repo_id("tsuba"), repo_id("kiosko"));
        let mut app = with_projects(
            &[
                ("t1", &tsuba),
                ("s1", &kiosko),
                ("logs", &ProyectoId::Sueltas),
            ],
            0,
        );
        let now = ahora();
        app.proyectos.tocar(&tsuba, None, now - 10);
        app.proyectos.tocar(&kiosko, None, now - 20);
        app.proyectos
            .tocar(&repo_id("mictlan"), None, now - 3 * 86_400);
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        let _ = app.action(Action::Cajon);
        let mut l = leidos(&[
            (
                &tsuba,
                vec![
                    wt("/x/tsuba", "main", true),
                    wt("/x/tsuba-feat-x", "feat/x", false),
                ],
            ),
            (&kiosko, vec![wt("/x/kiosko", "main", true)]),
        ]);
        l.cambios.insert(PathBuf::from("/x/tsuba-feat-x"), 3);
        listos(&mut app, l);
        let _ = app.update(Message::Frame(app.now + LENTO));
        app
    }

    /// Lo que mide una celda de Space Mono a `size`.
    fn adv(app: &App, size: f32) -> f32 {
        app.ui_advance * size / UI_SIZE
    }

    #[test]
    fn the_drawer_border_is_opaque() {
        // Ruling R14: iced (wgpu) mezcla un borde translúcido con el fondo de su caja en vez de componerlo, y por el
        // borde se vería la terminal. El de la hoja es `FILO`, opaco; al fundirse, se escala su alfa como el de todo.
        // (Las pruebas dibujan con tiny-skia, que sí compone: por eso se prueba el estilo y no los px.)
        assert_eq!(hoja_estilo(1.0).border.color, FILO);
        assert_eq!(FILO.a, 1.0);
        assert_eq!(hoja_estilo(0.5).border.color, fade(FILO, 0.5));
    }

    #[test]
    fn the_drawer_draws_like_the_mock() {
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let app = drawn();
        let w = app.window.width;
        let pixels = render(app.view(), Size::new(w, app.window.height));
        let at = app.cajon_rect();
        let rail = app.chrome.rail;
        // 330 px junto al riel, 8 px bajo el encabezado (`.cajon`), sobre `ALZADO` con su borde.
        assert_eq!(W, 330.0);
        assert_eq!(
            (at.x, at.y, at.w),
            (
                rail.x + rail.w + DESDE_RIEL,
                app.chrome.header.h + BAJO_ENCABEZADO,
                W
            )
        );
        assert!(is(px(&pixels, w, at.x + 4.0, at.y + 4.0), ALZADO));
        assert!(
            !is(px(&pixels, w, at.x, at.y + at.h / 2.0), ALZADO),
            "el borde"
        );
        let (x0, cw) = adentro(&app);

        // El buscador: 36 px con su borde, el texto a la izquierda y el atajo a la derecha.
        let fy = at.y + 1.0 + PAD_TOP;
        let medio = x0 + cw / 2.0;
        assert!(is(px(&pixels, w, medio, fy - 1.0), ALZADO));
        assert!(!is(px(&pixels, w, medio, fy), ALZADO), "su borde de arriba");
        assert!(
            !is(px(&pixels, w, medio, fy + FIELD_H - 1.0), ALZADO),
            "su borde de abajo"
        );
        assert!(is(px(&pixels, w, medio, fy + FIELD_H), ALZADO));
        assert!(
            !is(px(&pixels, w, x0, fy + FIELD_H / 2.0), ALZADO),
            "su borde izquierdo"
        );
        assert!(
            inked(&pixels, w, (x0 + FIELD_PAD, fy + 8.0, 40.0, FIELD_H - 16.0)),
            "lo que dice"
        );
        assert_eq!(atajo(Os::Mac), "⌘P");
        assert_eq!(atajo(Os::Linux), shortcut(Os::Linux, Action::Cajon));
        let tecla = atajo(app.os);
        let kbd_w = text_width(cells(&tecla), adv(&app, KBD_SIZE));
        let kbd_x = x0 + cw - FIELD_PAD - KBD_PAD[1] - 1.0 - kbd_w;
        assert!(
            inked(&pixels, w, (kbd_x, fy + 8.0, kbd_w, FIELD_H - 16.0)),
            "el atajo"
        );

        // Los grupos numerados, con su raya y, a la derecha, cuántos.
        assert_eq!(secciones(&app), ["01 ABIERTOS 3", "02 TODOS 1"]);
        let letra = |y: f32| (y + GRUPO_TOP - 1.0, GRUPO_LETRA_H + 2.0);
        for (k, l) in app.lineas().iter().enumerate() {
            let Linea::Grupo { cuantos, .. } = l else {
                continue;
            };
            let (y, h) = caja_de(&app, k);
            assert_eq!(h, GRUPO_H);
            assert!(
                !inked(&pixels, w, (x0, y, cw, GRUPO_TOP - 3.0)),
                "aire arriba"
            );
            let (ly, lh) = letra(y);
            let num_w = text_width(2, adv(&app, GRUPO_SIZE));
            assert!(
                inked(&pixels, w, (x0 + GRUPO_X, ly, num_w, lh)),
                "el número"
            );
            assert!(
                (ly as usize..(ly + lh) as usize)
                    .any(|r| !is(px(&pixels, w, medio, r as f32), ALZADO)),
                "la raya"
            );
            let n_w = text_width(cells(&cuantos.to_string()), adv(&app, GRUPO_SIZE));
            assert!(
                inked(&pixels, w, (x0 + cw - GRUPO_X - n_w, ly, n_w, lh)),
                "la cuenta"
            );
        }

        // El elegido, tsuba: la pastilla hueso de lado a lado, con las esquinas redondeadas; «//» en negro al 45 %, el
        // nombre en negro y el valor en negro al 65 %.
        let (y, h) = caja_de(&app, linea_de(&app, 0));
        assert_eq!(h, OP_H);
        let mitad = y + OP_H / 2.0;
        assert!(is(px(&pixels, w, x0 + 1.0, mitad), INK));
        assert!(is(px(&pixels, w, x0 + cw - 2.0, mitad), INK));
        assert!(!is(px(&pixels, w, x0, y), INK), "la esquina");
        let marca = (x0 + OP_PAD + CARA + GAP, y, MARCA_W, OP_H);
        let (dark, _) = extremes(&pixels, w, marca);
        assert!(stroke_of(dark, MARCA_EN_PASTILLA, INK), "{dark:?}");
        let nombre_w = text_width(cells("tsuba"), adv(&app, OP_SIZE));
        let (dark, _) = extremes(&pixels, w, (marca.0 + MARCA_W + GAP, y, nombre_w, OP_H));
        assert!(is(dark, NEGRO), "{dark:?}");
        let valor_w = text_width(cells("hace un momento"), adv(&app, VALOR_SIZE));
        let (dark, _) = extremes(&pixels, w, (x0 + cw - OP_PAD - valor_w, y, valor_w, OP_H));
        assert!(stroke_of(dark, VALOR_EN_PASTILLA, INK), "{dark:?}");
        // Su cara, el kanji en negro al 80 %: oscura, pero nunca negra.
        let (dark, _) = extremes(&pixels, w, (x0 + OP_PAD, y, CARA, OP_H));
        let [r, g, b, _] = KANJI_EN_PASTILLA.into_rgba8();
        assert!(
            dark[0] < 120 && dark[0] + 3 >= r && dark[1] + 3 >= g && dark[2] + 3 >= b,
            "{dark:?}"
        );

        // La cara chica de kiosko, en su renglón: la genérica de su nombre, escrita como letra nítida (M4) en su cuadro
        // de 22 px. Tiene tinta, más de dos tonos (la trama solo tiene tinta y fondo) y nada fuera del cuadro.
        let generica = kanji_generico("kiosko");
        assert_eq!(
            tramar_genericas()
                .into_iter()
                .find(|(k, _)| *k == generica)
                .and_then(|(_, t)| t.kanji),
            Some(generica)
        );
        let kiosko = renglon(&app, |f, _| {
            *f == abierto(&repo_id("kiosko"), vec![wt("/x/kiosko", "main", true)])
        });
        let (y, _) = caja_de(&app, linea_de(&app, kiosko));
        // Su nombre no trae color: va en el de reposo de su `Tocable`, `suave`, como antes.
        let nombre_w = text_width(cells("kiosko"), adv(&app, OP_SIZE));
        let (_, claro) = extremes(&pixels, w, (marca.0 + MARCA_W + GAP, y, nombre_w, OP_H));
        assert!(stroke_of(claro, SOFT_INK, ALZADO), "{claro:?}");
        let (fx, fy) = (x0 + OP_PAD, y + (OP_H - CARA) / 2.0);
        let bg = px(&pixels, w, fx - 2.0, fy);
        assert!(is(bg, ALZADO));
        let mut tones = vec![bg];
        for dy in 0..CARA as usize {
            for dx in 0..CARA as usize {
                let seen = px(&pixels, w, fx + dx as f32, fy + dy as f32);
                if !tones.contains(&seen) {
                    tones.push(seen);
                }
            }
        }
        assert!(tones.len() > 2, "nítida: {tones:?}");
        for d in 1..=2 {
            assert_eq!(px(&pixels, w, fx + CARA / 2.0, fy - d as f32), bg);
            assert_eq!(
                px(&pixels, w, fx + CARA / 2.0, fy + CARA - 1.0 + d as f32),
                bg
            );
        }

        // Un worktree cuelga de su proyecto a 42 px: «rama · línea · valor».
        let feat = del_worktree(&app, Path::new("/x/tsuba-feat-x"));
        let (y, h) = caja_de(&app, linea_de(&app, feat));
        assert_eq!(h, WT_H);
        assert!(!inked(&pixels, w, (x0, y, WT_X - 2.0, WT_H)), "con sangría");
        assert!(inked(&pixels, w, (x0 + WT_X, y, 20.0, WT_H)), "la rama");
        // En `apagado`, el reposo de su `Tocable`, como antes.
        let rama_w = text_width(cells("feat/x"), crate::font::advance(&app.family, WT_SIZE));
        let (_, claro) = extremes(&pixels, w, (x0 + WT_X, y, rama_w, WT_H));
        assert!(stroke_of(claro, MUTED, ALZADO), "{claro:?}");
        let cambios_w = text_width(cells("3 cambios"), adv(&app, VALOR_SIZE));
        assert!(
            inked(
                &pixels,
                w,
                (x0 + cw - OP_PAD - cambios_w, y, cambios_w, WT_H)
            ),
            "sus cambios"
        );
        assert!(
            (y as usize..(y + h) as usize)
                .any(|r| !is(px(&pixels, w, medio + 30.0, r as f32), ALZADO)),
            "la línea"
        );

        // «+ nuevo worktree», en su renglón de 24 px con la misma sangría: el texto y nada después.
        let nuevo = renglon(&app, |f, _| matches!(f, Fila::NuevoWorktree(_)));
        let (y, h) = caja_de(&app, linea_de(&app, nuevo));
        assert_eq!(h, MAS_H);
        let text_w = text_width(cells(NUEVO), adv(&app, MAS_SIZE));
        assert!(inked(&pixels, w, (x0 + WT_X, y, text_w, MAS_H)));
        assert!(
            !inked(&pixels, w, (x0, y, WT_X - 2.0, MAS_H)),
            "con sangría"
        );
        let after = x0 + WT_X + text_w + 4.0;
        assert!(!inked(&pixels, w, (after, y, x0 + cw - after, MAS_H)));

        // «Sueltas», un proyecto más al final de Abiertos: su 道 y cuántas pestañas tiene.
        let sueltas = renglon(&app, |f, _| *f == Fila::Sueltas(1));
        let (y, h) = caja_de(&app, linea_de(&app, sueltas));
        assert_eq!(h, OP_H);
        assert!(matches!(
            app.lineas()[linea_de(&app, sueltas) + 1],
            Linea::Grupo { n: 2, .. }
        ));
        assert!(inked(&pixels, w, (x0 + OP_PAD, y, CARA, OP_H)), "su 道");
        let uno_w = text_width(cells("1 pestaña"), adv(&app, VALOR_SIZE));
        assert!(
            inked(&pixels, w, (x0 + cw - OP_PAD - uno_w, y, uno_w, OP_H)),
            "cuántas"
        );
    }

    /// El ratón de `ev` por la interfaz, y la app asentada después: cada mensaje que no es un cuadro pone su reloj en
    /// `Instant::now()`, unos ms después de abrirse el cajón, que se vería apenas fundido.
    fn raton(ui: &mut Ui, app: &mut App, ev: mouse::Event) {
        ui.mouse(app, ev);
        asentar(app);
    }

    fn asentar(app: &mut App) {
        let _ = app.update(Message::Frame(app.now + LENTO));
    }

    /// El centro del renglón `r` del cajón: a lo ancho de lo de adentro, a media altura.
    fn centro(app: &App, r: usize) -> Point {
        let (y, h) = caja_de(app, linea_de(app, r));
        let (x0, cw) = adentro(app);
        Point::new(x0 + cw / 2.0, y + h / 2.0)
    }

    /// El fondo del renglón `r`: un px a 2 de su orilla izquierda (tras la sangría, si la lleva), a media altura, donde
    /// no hay letra.
    fn fondo_de(app: &App, pixels: &[u8], r: usize) -> [u8; 3] {
        let (y, h) = caja_de(app, linea_de(app, r));
        let filas = filas(app, &app.cajon.buscar);
        let sangria = match renglones(&filas)[r] {
            (f, Some(_)) if matches!(filas[f], Fila::Abierto { .. }) => WT_X - OP_PAD,
            (f, _) if matches!(filas[f], Fila::NuevoWorktree(_)) => WT_X - OP_PAD,
            _ => 0.0,
        };
        px(
            pixels,
            app.window.width,
            adentro(app).0 + sangria + 2.0,
            y + h / 2.0,
        )
    }

    #[test]
    fn the_keys_move_the_pill_and_the_pointer_keeps_its_row() {
        crate::palette::tests::space_mono();
        let t0 = Instant::now();
        let mut app = drawn();
        // Los de `drawn`: tsuba, sus worktrees main y feat/x, «+ nuevo worktree»…
        assert_eq!(app.cajon.chosen, 0);
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        let position = centro(&app, 2);
        raton(&mut ui, &mut app, mouse::Event::CursorMoved { position });
        ui.cuadro(&mut app, t0);
        ui.cuadro(&mut app, t0 + MEDIO);
        let encima = sobre(INK, FONDO_ENCIMA, ALZADO);
        let pixels = ui.pixeles(&app);
        assert!(is(fondo_de(&app, &pixels, 0), INK));
        assert!(is(fondo_de(&app, &pixels, 1), ALZADO));
        assert!(is(fondo_de(&app, &pixels, 2), encima));
        // Flecha abajo: la pastilla pasa de 0 a 1 con tiempo, en `MEDIO`; a la mitad, ninguno es hoja ni tinta.
        let t1 = t0 + Duration::from_millis(500);
        let _ = app.update(Message::CajonMover(1));
        asentar(&mut app);
        assert_eq!(app.cajon.chosen, 1);
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + MEDIO / 2);
        let pixels = ui.pixeles(&app);
        for r in [0, 1] {
            let p = fondo_de(&app, &pixels, r);
            assert!(!is(p, INK) && !is(p, ALZADO), "{r}: {p:?}");
        }
        ui.cuadro(&mut app, t1 + MEDIO);
        let pixels = ui.pixeles(&app);
        assert!(is(fondo_de(&app, &pixels, 0), ALZADO));
        assert!(is(fondo_de(&app, &pixels, 1), INK));
        // El puntero no se movió: el 2 sigue con tinta al 6 %.
        assert!(is(fondo_de(&app, &pixels, 2), encima));
    }

    #[test]
    fn pressing_the_cross_does_not_press_the_row() {
        crate::palette::tests::space_mono();
        let t0 = Instant::now();
        let mut app = drawn();
        let mictlan = renglon(&app, |f, _| matches!(f, Fila::Todo { .. }));
        let (_, at) = crate::panel_proyecto::tests::textos_bajo_el_encabezado(&app)
            .into_iter()
            .find(|(t, _)| t == EQUIS)
            .expect("la ×");
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        let position = at.center();
        raton(&mut ui, &mut app, mouse::Event::CursorMoved { position });
        ui.cuadro(&mut app, t0);
        ui.cuadro(&mut app, t0 + MEDIO);
        let encima = sobre(INK, FONDO_ENCIMA, ALZADO);
        assert!(is(fondo_de(&app, &ui.pixeles(&app), mictlan), encima));
        // Apretar la ×: a `RAPIDO`, el renglón sigue encendido, sin el 16 % y sin encogerse (su orilla sigue en su
        // lugar). Al soltar, la × pregunta y el renglón no se elige, que abriría el proyecto y cerraría el cajón.
        let t1 = t0 + Duration::from_millis(500);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonPressed(mouse::Button::Left),
        );
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + RAPIDO);
        let p = fondo_de(&app, &ui.pixeles(&app), mictlan);
        assert!(is(p, encima), "{p:?}");
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonReleased(mouse::Button::Left),
        );
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(app.cajon.chosen, 0);
        assert_eq!(app.cajon.quitar, Some(repo_id("mictlan")));
    }

    #[test]
    fn a_pressed_row_shrinks_like_a_row() {
        use crate::tocable::{ENCOGE, FONDO_PRESION};

        crate::palette::tests::space_mono();
        // El elegido (tsuba, en la pastilla) y uno que no (kiosko): presionados, los dos encogen a `ENCOGE_RENGLON`, un
        // renglón grande, y no a `ENCOGE`, que en todo el ancho se come más de 4 px de cada orilla.
        for (nombre, lleno) in [
            ("tsuba", look::claro()),
            ("kiosko", sobre(INK, FONDO_PRESION, ALZADO)),
        ] {
            let t0 = Instant::now();
            let mut app = drawn();
            let r = renglon(
                &app,
                |f, _| matches!(f, Fila::Abierto { id, .. } if *id == repo_id(nombre)),
            );
            let mut ui = Ui::new(&app);
            ui.cuadro(&mut app, t0);
            let position = centro(&app, r);
            raton(&mut ui, &mut app, mouse::Event::CursorMoved { position });
            raton(
                &mut ui,
                &mut app,
                mouse::Event::ButtonPressed(mouse::Button::Left),
            );
            ui.cuadro(&mut app, t0);
            ui.cuadro(&mut app, t0 + MEDIO);
            let pixels = ui.pixeles(&app);
            let (x0, cw) = adentro(&app);
            let w = app.window.width;
            let orilla = |e: f32| x0 + cw * (1.0 - e) / 2.0;
            assert!(orilla(ENCOGE) > orilla(ENCOGE_RENGLON) + 2.0, "{cw}");
            let p = px(&pixels, w, orilla(ENCOGE_RENGLON) + 1.0, position.y);
            assert!(is(p, lleno), "{nombre}: {p:?}");
            let p = px(&pixels, w, orilla(ENCOGE_RENGLON) - 1.0, position.y);
            assert!(is(p, ALZADO), "{nombre}: {p:?}");
        }
    }

    #[test]
    fn a_drawer_row_is_a_hand() {
        use crate::tocable::tests::{Viva, mano};

        let mut app = drawn();
        let size = Size::new(app.window.width, app.window.height);
        let kiosko = renglon(
            &app,
            |f, _| matches!(f, Fila::Abierto { id, .. } if *id == repo_id("kiosko")),
        );
        let sobre_el = mouse::Cursor::Available(centro(&app, kiosko));
        let v = Viva::de(app.cajon_view(), size);
        assert_eq!(mano(&v, sobre_el), mouse::Interaction::Pointer);
        drop(v);
        // Cerrado, mientras se funde, ya no responde: la flecha de siempre, que no pide nada.
        let _ = app.action(Action::Cajon);
        assert_ne!(app.layers.top(), Some(&Layer::Cajon));
        let v = Viva::de(app.cajon_view(), size);
        assert_eq!(mano(&v, sobre_el), mouse::Interaction::None);
    }

    #[test]
    fn a_long_branch_keeps_its_value() {
        crate::palette::tests::space_mono();
        let mut app = drawn();
        let tsuba = repo_id("tsuba");
        let largo = wt(
            "/x/tsuba-largo",
            "v1/plan-6c-marco-v2-con-un-nombre-larguisimo",
            false,
        );
        let todos = vec![wt("/x/tsuba", "main", true), largo.clone()];
        let mut l = leidos(&[(&tsuba, todos.clone())]);
        l.cambios.insert(largo.dir.clone(), 3);
        listos(&mut app, l);
        let (x0, cw) = adentro(&app);
        // El valor queda entero y la rama se corta con «…», y juntos, con la línea entre ellos, caben.
        let (rama, valor) = app.partes_wt(&tsuba, &todos, 1, cw);
        let valor = valor.expect("sus cambios");
        assert_eq!(valor.texto, "3 cambios");
        assert!(
            rama.starts_with("v1/plan-6c") && rama.ends_with('…'),
            "{rama}"
        );
        let rama_w = text_width(cells(&rama), crate::font::advance(&app.family, WT_SIZE));
        assert!(
            rama_w + 2.0 * GAP + WT_LINEA_MIN + app.valor_w(&valor) <= cw - WT_X - OP_PAD,
            "{rama_w}"
        );
        // Dibujado: el valor se ve junto al borde y nada pasa de él.
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), Size::new(app.window.width, app.window.height));
        let w = app.window.width;
        let at = app.cajon_rect();
        let r = del_worktree(&app, &largo.dir);
        let (y, h) = caja_de(&app, linea_de(&app, r));
        let valor_w = app.valor_w(&valor);
        assert!(
            inked(&pixels, w, (x0 + cw - OP_PAD - valor_w, y, valor_w, h)),
            "el valor"
        );
        let fuera = x0 + cw - OP_PAD + 1.0;
        assert!(
            !inked(&pixels, w, (fuera, y, at.x + at.w - 1.0 - fuera, h)),
            "nada pasa del borde"
        );
    }

    /// Dibuja el cajón de `drawn` y lo guarda al doble, sin suavizar, en PNG en `TSUBA_CAJON_PNG`, para compararlo a
    /// ojo con el boceto: `TSUBA_CAJON_PNG=cajon.png cargo test -p tsuba paints_the_drawer -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_drawer() {
        const ZOOM: u32 = 2;
        let out = std::env::var("TSUBA_CAJON_PNG").expect("falta TSUBA_CAJON_PNG");
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let mut app = drawn();
        app.badges
            .insert(100, ("agentes".into(), tsuba_plugin::RunState::Working));
        let pixels = render(app.view(), Size::new(app.window.width, app.window.height));
        let at = app.cajon_rect();
        // Con un margen alrededor, para ver su borde contra la terminal.
        let (x0, y0) = ((at.x - 12.0) as u32, (at.y - 12.0) as u32);
        let (w, h) = (at.w as u32 + 24, at.h as u32 + 24);
        let width = app.window.width as u32;
        let mut zoomed = Vec::with_capacity((w * h * 4 * ZOOM * ZOOM) as usize);
        for y in 0..h * ZOOM {
            for x in 0..w * ZOOM {
                let at = (((y0 + y / ZOOM) * width + x0 + x / ZOOM) * 4) as usize;
                zoomed.extend_from_slice(&pixels[at..at + 4]);
            }
        }
        ::image::save_buffer(
            out,
            &zoomed,
            w * ZOOM,
            h * ZOOM,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn the_chosen_row_stays_when_the_worktrees_arrive() {
        let (a, c) = (repo_id("a"), repo_id("c"));
        let mut app = with_projects(&[("a1", &a)], 0);
        let now = ahora();
        app.proyectos.tocar(&a, None, now - 10);
        app.proyectos.tocar(&c, None, now - 20);
        let _ = app.action(Action::Cajon);
        let es_c = |f: &Fila, _: Option<&Worktree>| matches!(f, Fila::Todo { id, .. } if *id == c);
        let antes = renglon(&app, es_c);
        let _ = app.update(Message::CajonMover(antes as i32));
        assert_eq!(app.cajon.chosen, antes);
        // Llegan los worktrees de A: sus renglones entran arriba, y el elegido sigue siendo C.
        // Y C ya no está en el disco: su renglón cambia, pero es el mismo.
        let mut leidos = leidos(&[(
            &a,
            vec![wt("/x/a", "main", true), wt("/x/a-feat-x", "feat/x", false)],
        )]);
        leidos.faltan.insert(c.clone());
        listos(&mut app, leidos);
        let despues = renglon(&app, es_c);
        assert_eq!(despues, antes + 2);
        assert_eq!(app.cajon.chosen, despues);
    }

    /// Un riel bajo con seis proyectos abiertos: el conteo «+N» se ve.
    fn con_conteo() -> App {
        let ids: Vec<ProyectoId> = (0..6).map(|i| repo_id(&format!("p{i}"))).collect();
        let tabs: Vec<(String, &ProyectoId)> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (format!("t{i}"), id))
            .collect();
        let tabs: Vec<(&str, &ProyectoId)> = tabs.iter().map(|(n, id)| (n.as_str(), *id)).collect();
        let mut app = with_projects(&tabs, 0);
        let _ = app.update(Message::Window(window::Event::Resized(Size::new(
            1200.0, 420.0,
        ))));
        app
    }

    #[test]
    fn the_count_opens_the_drawer_on_release() {
        use crate::palette::tests::Ui;
        use iced::{Point, mouse};

        let mut app = con_conteo();
        let at = app.cuenta_rect().expect("el conteo se ve");
        let sobre = Point::new(at.x + at.w / 2.0, at.y + at.h / 2.0);
        // Un lugar del riel que no hace nada: el hueco entre la última cara y el conteo.
        let quieto = Point::new(sobre.x, at.y - 3.0);
        let mut ui = Ui::new(&app);
        // Un arrastre que empieza fuera y se suelta sobre el conteo no lo abre.
        ui.mouse(&mut app, mouse::Event::CursorMoved { position: quieto });
        ui.mouse(&mut app, mouse::Event::ButtonPressed(mouse::Button::Left));
        ui.mouse(&mut app, mouse::Event::CursorMoved { position: sobre });
        ui.mouse(&mut app, mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(app.layers.top(), None);
        // Como todo lo que se toca, apretar todavía no lo abre; soltar encima sí.
        ui.mouse(&mut app, mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(app.layers.top(), None);
        ui.mouse(&mut app, mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        // Con el cajón abierto, otro clic en el conteo lo deja como está: no lo vacía ni vuelve a leer.
        let _ = app.update(Message::CajonBuscar("p1".into()));
        let pedido = app.cajon.pedido;
        ui.click(&mut app, sobre);
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(
            (app.cajon.buscar.as_str(), app.cajon.pedido),
            ("p1", pedido)
        );
        // Un clic fuera del cajón y del conteo sí lo cierra.
        ui.click(&mut app, quieto);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn the_window_keeps_its_size() {
        // Una ventana pequeña: el cajón no pasa del cuerpo, y la lista corre para que se vea el elegido.
        let mut app = drawn();
        let _ = app.update(Message::Window(window::Event::Resized(Size::new(
            700.0, 300.0,
        ))));
        let at = app.cajon_rect();
        let body = app.body();
        assert!(at.y + at.h <= body.y + body.h, "{at:?} en {body:?}");
        assert!(at.x + at.w <= body.x + body.w, "{at:?} en {body:?}");
        let n = renglones(&filas(&app, "")).len();
        app.cajon.chosen = n - 1;
        let (filas, renglones, lineas) = app.armado();
        let altos: Vec<f32> = lineas.iter().map(|l| alto(l, &filas, &renglones)).collect();
        let (_, room) = rect(&app.chrome, altos.iter().sum());
        let en = linea_de(&app, n - 1);
        let vista = ventana(&altos, en, room);
        assert!(vista.contains(&en), "{vista:?} sin {en}");
        assert!(altos[vista].iter().sum::<f32>() <= room);
    }

    #[test]
    fn the_glance_says_what_the_drawer_says() {
        // En español, lo mismo que el cajón; en inglés, traducido.
        let estados = [
            None,
            Some(RunState::Working),
            Some(RunState::Blocked),
            Some(RunState::Done),
            Some(RunState::Error),
            Some(RunState::Idle),
        ];
        for estado in estados {
            for cambios in [None, Some(0), Some(1), Some(3)] {
                assert_eq!(
                    dice_de_wt(estado, cambios, "es"),
                    valor_wt(false, estado, cambios).map(|v| v.texto),
                    "{estado:?} {cambios:?}"
                );
            }
        }
        let en = |estado, cambios| dice_de_wt(estado, cambios, "en");
        assert_eq!(
            en(Some(RunState::Blocked), Some(3)).as_deref(),
            Some("asks permission")
        );
        assert_eq!(en(None, Some(0)).as_deref(), Some("clean"));
        assert_eq!(en(None, Some(3)).as_deref(), Some("3 changes"));
        assert_eq!(en(None, None), None);
    }

    #[test]
    fn each_state_value_reads_its_role() {
        let t = crate::look::tests::roles_distintos();
        let _hueso = crate::look::tests::poner(t);
        // La palabra de «trabajando» va tenue: el color lo lleva su punto.
        assert_eq!(valor_estado(RunState::Working, false).color, t.tenue);
        assert_eq!(valor_estado(RunState::Error, false).color, t.peligro);
    }
}
