//! El protocolo entre la app y `tsuba-sesion`. Cada mensaje va enmarcado: su largo en un `u32` little-endian, un byte
//! con su tipo y el cuerpo. La pantalla (`FromSession::Frame`) va en binario; todo lo demás, en JSON. Lo explica
//! `docs/sesiones.md`.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tsuba_term::{
    Attrs, Cell, Cmd, Colocacion, Cursor, CursorStyle, Event, Frame, GridSize, Imagen, Palette,
    Scrollbar, Width,
};

/// La versión del protocolo. Va en el saludo de cada lado (`Hello` y `Welcome`) y en el nombre del socket.
pub const SESSION_VERSION: u32 = 2;

/// Un mensaje de más de 16 MiB (tipo y cuerpo) no se lee: se rechaza y se cierra la conexión.
pub const MAX_MSG: usize = 16 << 20;

/// El panel: el `PaneId` de la app, que `tsuba-sesion` acepta tal cual.
pub type PaneN = u64;

/// Abrir un panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    pub pane: PaneN,
    pub size: GridSize,
    pub palette: Palette,
    #[serde(serialize_with = "lossy")]
    pub cwd: Option<PathBuf>,
    /// El programa y sus argumentos; `None` es la shell del usuario.
    pub program: Option<(String, Vec<String>)>,
    /// Se suma al entorno del panel.
    pub env: Vec<(String, String)>,
}

/// Lo que la app le manda a `tsuba-sesion`.
#[derive(Clone, Debug, PartialEq)]
pub enum ToSession {
    /// El saludo: el primer mensaje de la app.
    Hello {
        version: u32,
    },
    Spawn(Spawn),
    Cmd {
        pane: PaneN,
        cmd: Cmd,
    },
    Close {
        pane: PaneN,
    },
    /// La app se va y deja los paneles corriendo.
    Detach,
    /// Cuelga todos los paneles.
    KillAll,
    /// Los colores por omisión de todos los paneles abiertos: cambió el tema, o la app acaba de conectarse.
    SetPalette {
        palette: Palette,
    },
}

/// Un panel, como lo encuentra la app al conectarse: vivo, o salido y todavía sin cerrar (`exited`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaneInfo {
    pub pane: PaneN,
    pub title: Option<String>,
    /// La carpeta que avisó el programa (OSC 7).
    #[serde(serialize_with = "lossy")]
    pub pwd: Option<PathBuf>,
    /// El programa en primer plano; `None` es la shell.
    pub program: Option<String>,
    /// La carpeta de la shell del panel según el sistema (`Pane::process_cwd`); sirve aunque no mande OSC 7.
    #[serde(serialize_with = "lossy")]
    pub cwd: Option<PathBuf>,
    /// La línea de comando del programa en primer plano, la última que se leyó; `None` con la shell. Un
    /// `tsuba-sesion` anterior no la manda: se lee `None`.
    #[serde(default)]
    pub command: Option<Vec<String>>,
    /// Su programa ya salió, con este código.
    pub exited: Option<i32>,
    /// Hubo salida nueva mientras no había app.
    pub news: bool,
    /// El último `Event::ProgramStatus` de cada id.
    pub status: Vec<Event>,
}

/// El saludo de `tsuba-sesion`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub version: u32,
    pub sesion_pid: u32,
    /// Cuánto estuvo sin app, en segundos.
    pub away_secs: u64,
    pub panes: Vec<PaneInfo>,
    /// Uno más que el id más alto que aceptó en un `Spawn` (`0` si ninguno), aunque ese panel ya se haya cerrado: la
    /// app no reparte ids por debajo, así no repite uno entre arranques (Ruling R39). No es de las claves que no
    /// cambian.
    #[serde(default)]
    pub next_pane: PaneN,
}

/// Lo que `tsuba-sesion` le manda a la app.
#[derive(Clone, Debug, PartialEq)]
pub enum FromSession {
    Welcome(Welcome),
    /// Ya hay otra app conectada.
    Busy {
        reason: String,
    },
    Frame {
        pane: PaneN,
        frame: Frame,
    },
    Events {
        pane: PaneN,
        events: Vec<Event>,
    },
    /// Cambió el programa en primer plano o la carpeta de la shell (como `PaneInfo`).
    Where {
        pane: PaneN,
        program: Option<String>,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
    },
    Exited {
        pane: PaneN,
        code: Option<i32>,
    },
    SpawnFailed {
        pane: PaneN,
        why: String,
    },
}

/// Por qué no se pudo leer un mensaje.
#[derive(Debug)]
pub enum Bad {
    Io(io::Error),
    /// El largo que anunció; no se leyó nada más.
    TooLong(usize),
    Malformed(String),
    /// Un saludo (`Hello` o `Welcome`) de otra versión del protocolo.
    Version(u32),
}

/// Un mensaje que sabe escribirse y leerse: su byte de tipo y su cuerpo, sin el largo.
pub trait Wire: Sized {
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(b: &[u8]) -> Result<Self, Bad>;
}

// Los tipos de mensaje: hacia `tsuba-sesion` del 0x01 en adelante, hacia la app del 0x81. Los del saludo (`HELLO`,
// `WELCOME` y `BUSY`) no cambian entre versiones.
const HELLO: u8 = 0x01;
const SPAWN: u8 = 0x02;
const CMD: u8 = 0x03;
const CLOSE: u8 = 0x04;
const DETACH: u8 = 0x05;
const KILL_ALL: u8 = 0x06;
const SET_PALETTE: u8 = 0x07;
pub(crate) const WELCOME: u8 = 0x81;
const BUSY: u8 = 0x82;
const FRAME: u8 = 0x83;
const EVENTS: u8 = 0x84;
const WHERE: u8 = 0x85;
const EXITED: u8 = 0x86;
const SPAWN_FAILED: u8 = 0x87;

// Los cuerpos en JSON de las variantes con campos sueltos. Los de `Cmd` y `Events` son genéricos para escribirse con
// referencias: son los más frecuentes y pueden ser grandes (un pegado, un texto copiado).
#[derive(Serialize, Deserialize)]
struct Greeting {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct PaneCmd<C> {
    pane: PaneN,
    cmd: C,
}

#[derive(Serialize, Deserialize)]
struct PaneOnly {
    pane: PaneN,
}

#[derive(Serialize, Deserialize)]
struct PaletteOnly {
    palette: Palette,
}

#[derive(Serialize, Deserialize)]
struct Reason {
    reason: String,
}

#[derive(Serialize, Deserialize)]
struct PaneEvents<E> {
    pane: PaneN,
    events: E,
}

#[derive(Serialize, Deserialize)]
struct PaneWhere {
    pane: PaneN,
    program: Option<String>,
    #[serde(serialize_with = "lossy")]
    cwd: Option<PathBuf>,
    /// Como `PaneInfo::command`.
    #[serde(default)]
    command: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
struct PaneExit {
    pane: PaneN,
    code: Option<i32>,
}

#[derive(Serialize, Deserialize)]
struct PaneWhy {
    pane: PaneN,
    why: String,
}

/// Una ruta que no es UTF-8 (en Linux puede haberlas) va con � en lo que no se lee: JSON no tiene cómo llevarla, y
/// fallar al escribirla tumbaría `tsuba-sesion` con todas sus terminales.
fn lossy<S: serde::Serializer>(path: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
    path.as_ref().map(|p| p.to_string_lossy()).serialize(s)
}

impl Wire for ToSession {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            ToSession::Hello { version } => json(out, HELLO, &Greeting { version: *version }),
            ToSession::Spawn(spawn) => json(out, SPAWN, spawn),
            ToSession::Cmd { pane, cmd } => json(out, CMD, &PaneCmd { pane: *pane, cmd }),
            ToSession::Close { pane } => json(out, CLOSE, &PaneOnly { pane: *pane }),
            ToSession::Detach => out.push(DETACH),
            ToSession::KillAll => out.push(KILL_ALL),
            ToSession::SetPalette { palette } => {
                json(out, SET_PALETTE, &PaletteOnly { palette: *palette })
            }
        }
    }

    /// Un `Hello` de otra versión es `Bad::Version`.
    fn decode(b: &[u8]) -> Result<Self, Bad> {
        let (&kind, body) = b
            .split_first()
            .ok_or_else(|| malformed("un mensaje sin tipo"))?;
        Ok(match kind {
            HELLO => ToSession::Hello {
                version: greeting(body)?,
            },
            SPAWN => ToSession::Spawn(from_json(body)?),
            CMD => {
                let PaneCmd { pane, cmd } = from_json(body)?;
                ToSession::Cmd { pane, cmd }
            }
            CLOSE => ToSession::Close {
                pane: from_json::<PaneOnly>(body)?.pane,
            },
            DETACH => {
                empty(body)?;
                ToSession::Detach
            }
            KILL_ALL => {
                empty(body)?;
                ToSession::KillAll
            }
            SET_PALETTE => ToSession::SetPalette {
                palette: from_json::<PaletteOnly>(body)?.palette,
            },
            _ => {
                return Err(malformed(format!(
                    "un tipo de mensaje que no existe: 0x{kind:02x}"
                )));
            }
        })
    }
}

impl Wire for FromSession {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            FromSession::Welcome(welcome) => json(out, WELCOME, welcome),
            FromSession::Busy { reason } => json(
                out,
                BUSY,
                &Reason {
                    reason: reason.clone(),
                },
            ),
            FromSession::Frame { pane, frame } => encode_frame(out, *pane, frame),
            FromSession::Events { pane, events } => json(
                out,
                EVENTS,
                &PaneEvents {
                    pane: *pane,
                    events,
                },
            ),
            FromSession::Where {
                pane,
                program,
                cwd,
                command,
            } => json(
                out,
                WHERE,
                &PaneWhere {
                    pane: *pane,
                    program: program.clone(),
                    cwd: cwd.clone(),
                    command: command.clone(),
                },
            ),
            FromSession::Exited { pane, code } => json(
                out,
                EXITED,
                &PaneExit {
                    pane: *pane,
                    code: *code,
                },
            ),
            FromSession::SpawnFailed { pane, why } => json(
                out,
                SPAWN_FAILED,
                &PaneWhy {
                    pane: *pane,
                    why: why.clone(),
                },
            ),
        }
    }

    /// Un `Welcome` de otra versión es `Bad::Version`, aunque el resto de sus campos no se lea.
    fn decode(b: &[u8]) -> Result<Self, Bad> {
        let (&kind, body) = b
            .split_first()
            .ok_or_else(|| malformed("un mensaje sin tipo"))?;
        Ok(match kind {
            WELCOME => {
                greeting(body)?;
                FromSession::Welcome(from_json(body)?)
            }
            BUSY => FromSession::Busy {
                reason: from_json::<Reason>(body)?.reason,
            },
            FRAME => {
                let (pane, frame) = decode_frame(body)?;
                FromSession::Frame { pane, frame }
            }
            EVENTS => {
                let PaneEvents { pane, events } = from_json(body)?;
                FromSession::Events { pane, events }
            }
            WHERE => {
                let PaneWhere {
                    pane,
                    program,
                    cwd,
                    command,
                } = from_json(body)?;
                FromSession::Where {
                    pane,
                    program,
                    cwd,
                    command,
                }
            }
            EXITED => {
                let PaneExit { pane, code } = from_json(body)?;
                FromSession::Exited { pane, code }
            }
            SPAWN_FAILED => {
                let PaneWhy { pane, why } = from_json(body)?;
                FromSession::SpawnFailed { pane, why }
            }
            _ => {
                return Err(malformed(format!(
                    "un tipo de mensaje que no existe: 0x{kind:02x}"
                )));
            }
        })
    }
}

/// Escribe el mensaje con su largo, de una vez. Uno que pasaría de `MAX_MSG` no se escribe: el otro lado lo
/// rechazaría y cerraría la conexión.
pub fn write_msg<T: Wire>(w: &mut impl Write, msg: &T) -> io::Result<()> {
    let mut buf = vec![0; 4];
    msg.encode(&mut buf);
    let len = buf.len() - 4;
    if len > MAX_MSG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("un mensaje de {len} bytes pasa del tope de {MAX_MSG}"),
        ));
    }
    buf[..4].copy_from_slice(&(len as u32).to_le_bytes());
    w.write_all(&buf)
}

/// Lee un mensaje. El largo se revisa antes de leer el cuerpo, que crece con lo que llega y no con lo que se anunció.
/// Si la conexión se cierra antes del largo es `Bad::Io` (el otro lado se fue); a media mensaje, `Bad::Malformed`.
pub fn read_msg<T: Wire>(r: &mut impl Read) -> Result<T, Bad> {
    let mut head = [0; 4];
    r.read_exact(&mut head).map_err(Bad::Io)?;
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_MSG {
        return Err(Bad::TooLong(len));
    }
    let mut buf = Vec::new();
    r.take(len as u64).read_to_end(&mut buf).map_err(Bad::Io)?;
    if buf.len() < len {
        return Err(malformed(format!(
            "el mensaje se cortó en {} de {len} bytes",
            buf.len()
        )));
    }
    T::decode(&buf)
}

fn malformed(why: impl Into<String>) -> Bad {
    Bad::Malformed(why.into())
}

fn json(out: &mut Vec<u8>, kind: u8, body: &impl Serialize) {
    out.push(kind);
    // Lo único que podría fallar son rutas que no son UTF-8. Las de los mensajes van con `lossy`; la de
    // `Event::Pwd` (en `Events` y en `PaneInfo.status`) va sin él porque siempre nace de un `String`
    // (`decode_file_uri` en `tsuba-term/src/effects.rs` da `None` si no es UTF-8). Si eso cambia, esto se cae.
    serde_json::to_writer(out, body)
        .expect("un mensaje del protocolo siempre se escribe como JSON");
}

fn from_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Bad> {
    serde_json::from_slice(body).map_err(|e| malformed(e.to_string()))
}

fn empty(body: &[u8]) -> Result<(), Bad> {
    if body.is_empty() {
        Ok(())
    } else {
        Err(malformed("un mensaje sin cuerpo trae cuerpo"))
    }
}

/// La versión de un saludo; si es otra, `Bad::Version`. Solo lee `version`: el resto puede ser de otra forma.
fn greeting(body: &[u8]) -> Result<u32, Bad> {
    let Greeting { version } = from_json(body)?;
    if version == SESSION_VERSION {
        Ok(version)
    } else {
        Err(Bad::Version(version))
    }
}

// La pantalla en binario (el formato está en docs/sesiones.md). Las banderas de un byte no aceptan bits de más.
const FRAME_FULL: u8 = 1;
const FRAME_CURSOR: u8 = 2;
/// Después de las filas va la lista de imágenes de kitty (`Frame::imagenes`). Un `tsuba-sesion` de antes nunca la pone,
/// así que una app nueva todavía lee sus pantallas: no cambia la versión.
const FRAME_IMAGENES: u8 = 4;
/// Lo menos que ocupa una imagen en el cable (todo menos los píxeles), y cuántas puede traer una pantalla.
const MIN_IMAGEN: usize = 8 + 4 * 11 + 1;
pub const FRAME_IMAGENES_MAX: usize = 256;
const CURSOR_BLINKING: u8 = 1;
const CURSOR_WIDE: u8 = 2;
const CELL_WIDTH: u8 = 0b11;
const CELL_BG: u8 = 4;
const CELL_SELECTED: u8 = 8;
/// Lo menos que ocupa una fila (`y` y un largo) y una celda (banderas, atributos, `fg` y un largo).
const MIN_ROW: usize = 3;
const MIN_CELL: usize = 6;
/// La pantalla más grande que se lee: filas de `y` menor que `FRAME_ROWS_MAX` (y no más que esas), de hasta
/// `FRAME_COLS_MAX` celdas. Una de 8K con letra de 8 puntos tiene unas 770 × 430. Sin estos topes, un mensaje de 16 MiB
/// lleno de filas vacías (3 bytes cada una en el cable, unos 24 en memoria) ocuparía 134 MB al leerse (M1.1). Con
/// ellos, una pantalla leída, o varias juntas con `Frame::merge`, no pasa de 1 024 × 1 024 celdas.
pub const FRAME_ROWS_MAX: usize = 1024;
pub const FRAME_COLS_MAX: usize = 1024;

fn encode_frame(out: &mut Vec<u8>, pane: PaneN, frame: &Frame) {
    let cells: usize = frame.rows.iter().map(|(_, row)| row.len()).sum();
    out.reserve(64 + frame.rows.len() * 4 + cells * 10);
    out.push(FRAME);
    out.extend_from_slice(&pane.to_le_bytes());
    let mut flags = 0;
    if frame.full {
        flags |= FRAME_FULL;
    }
    if frame.cursor.is_some() {
        flags |= FRAME_CURSOR;
    }
    if frame.imagenes.is_some() {
        flags |= FRAME_IMAGENES;
    }
    out.push(flags);
    if let Some(c) = &frame.cursor {
        out.extend_from_slice(&c.x.to_le_bytes());
        out.extend_from_slice(&c.y.to_le_bytes());
        out.push(match c.style {
            CursorStyle::Bar => 0,
            CursorStyle::Block => 1,
            CursorStyle::Underline => 2,
            CursorStyle::Hollow => 3,
        });
        let mut cflags = 0;
        if c.blinking {
            cflags |= CURSOR_BLINKING;
        }
        if c.wide {
            cflags |= CURSOR_WIDE;
        }
        out.push(cflags);
    }
    let bar = &frame.scrollbar;
    for n in [bar.total, bar.offset, bar.len] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    varint(out, frame.rows.len() as u64);
    for (y, row) in &frame.rows {
        out.extend_from_slice(&y.to_le_bytes());
        varint(out, row.len() as u64);
        for cell in row.iter() {
            let mut cflags = match cell.width {
                Width::Narrow => 0,
                Width::Wide => 1,
                Width::Spacer => 2,
            };
            if cell.bg.is_some() {
                cflags |= CELL_BG;
            }
            if cell.selected {
                cflags |= CELL_SELECTED;
            }
            out.push(cflags);
            out.push(cell.attrs.0);
            out.extend_from_slice(&cell.fg);
            if let Some(bg) = cell.bg {
                out.extend_from_slice(&bg);
            }
            varint(out, cell.text.len() as u64);
            out.extend_from_slice(cell.text.as_bytes());
        }
    }
    if let Some(imagenes) = &frame.imagenes {
        varint(out, imagenes.len() as u64);
        for c in imagenes {
            let i = &c.imagen;
            out.extend_from_slice(&i.generacion.to_le_bytes());
            for n in [i.ancho, i.alto, c.ancho_px, c.alto_px]
                .into_iter()
                .chain(c.fuente)
            {
                out.extend_from_slice(&n.to_le_bytes());
            }
            for n in [c.col, c.fila, c.z] {
                out.extend_from_slice(&n.to_le_bytes());
            }
            // Los píxeles, si van: ancho × alto × 4 bytes, sin largo aparte.
            match &i.rgba {
                Some(rgba) => {
                    out.push(1);
                    out.extend_from_slice(rgba);
                }
                None => out.push(0),
            }
        }
    }
}

/// LEB128: siete bits por byte, el más alto dice si sigue otro.
fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn decode_frame(body: &[u8]) -> Result<(PaneN, Frame), Bad> {
    let mut r = Bytes(body);
    let pane = r.u64()?;
    let flags = r.flags(FRAME_FULL | FRAME_CURSOR | FRAME_IMAGENES)?;
    let cursor = if flags & FRAME_CURSOR != 0 {
        let x = r.u16()?;
        let y = r.u16()?;
        let style = match r.u8()? {
            0 => CursorStyle::Bar,
            1 => CursorStyle::Block,
            2 => CursorStyle::Underline,
            3 => CursorStyle::Hollow,
            s => return Err(malformed(format!("un cursor de estilo {s}"))),
        };
        let cflags = r.flags(CURSOR_BLINKING | CURSOR_WIDE)?;
        Some(Cursor {
            x,
            y,
            style,
            blinking: cflags & CURSOR_BLINKING != 0,
            wide: cflags & CURSOR_WIDE != 0,
        })
    } else {
        None
    };
    let scrollbar = Scrollbar {
        total: r.u64()?,
        offset: r.u64()?,
        len: r.u64()?,
    };
    let n = r.count(MIN_ROW, FRAME_ROWS_MAX)?;
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let y = r.u16()?;
        if usize::from(y) >= FRAME_ROWS_MAX {
            return Err(malformed(format!("una fila fuera de la pantalla: {y}")));
        }
        let n = r.count(MIN_CELL, FRAME_COLS_MAX)?;
        let mut cells = Vec::with_capacity(n);
        for _ in 0..n {
            cells.push(r.cell()?);
        }
        rows.push((y, Arc::from(cells)));
    }
    let imagenes = if flags & FRAME_IMAGENES != 0 {
        let n = r.count(MIN_IMAGEN, FRAME_IMAGENES_MAX)?;
        let mut lista = Vec::with_capacity(n);
        for _ in 0..n {
            lista.push(r.colocacion()?);
        }
        Some(lista)
    } else {
        None
    };
    if !r.0.is_empty() {
        return Err(malformed("sobran bytes después de la pantalla"));
    }
    let frame = Frame {
        rows,
        cursor,
        scrollbar,
        full: flags & FRAME_FULL != 0,
        imagenes,
    };
    Ok((pane, frame))
}

/// Lo que falta por leer de una pantalla.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        if n > self.0.len() {
            return Err(malformed("la pantalla se cortó"));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Bad> {
        let mut a = [0; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Bad> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Bad> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, Bad> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, Bad> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    /// Una imagen de kitty con su lugar. Sus píxeles, si van, miden exactamente ancho × alto × 4: un tamaño falso no
    /// reserva nada, porque `take` falla antes si no están en el mensaje.
    fn colocacion(&mut self) -> Result<Colocacion, Bad> {
        let generacion = self.u64()?;
        let [ancho, alto, ancho_px, alto_px, fx, fy, fw, fh] = [(); 8].map(|_| self.u32());
        let (ancho, alto) = (ancho?, alto?);
        let col = self.i32()?;
        let fila = self.i32()?;
        let z = self.i32()?;
        let rgba = match self.u8()? {
            0 => None,
            1 => {
                let largo = (ancho as usize)
                    .checked_mul(alto as usize)
                    .and_then(|n| n.checked_mul(4))
                    .ok_or_else(|| malformed("una imagen demasiado grande"))?;
                Some(Arc::from(self.take(largo)?))
            }
            b => return Err(malformed(format!("una imagen con píxeles {b}"))),
        };
        Ok(Colocacion {
            imagen: Arc::new(Imagen {
                generacion,
                ancho,
                alto,
                rgba,
            }),
            col,
            fila,
            ancho_px: ancho_px?,
            alto_px: alto_px?,
            fuente: [fx?, fy?, fw?, fh?],
            z,
        })
    }

    /// Un byte de banderas; un bit fuera de `known` es un error.
    fn flags(&mut self, known: u8) -> Result<u8, Bad> {
        let b = self.u8()?;
        if b & !known != 0 {
            return Err(malformed(format!("banderas que no existen: 0x{b:02x}")));
        }
        Ok(b)
    }

    fn varint(&mut self) -> Result<u64, Bad> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            if shift == 63 && b > 1 {
                break;
            }
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(n);
            }
        }
        Err(malformed("un número de más de 64 bits"))
    }

    /// Cuántas cosas siguen, si no pasan de `max` y caben en lo que queda (cada una ocupa al menos `min` bytes). Así
    /// un largo falso no reserva memoria de más; lo que sí se reserva lo acotan los topes de la pantalla
    /// (`FRAME_ROWS_MAX`, `FRAME_COLS_MAX`), no el largo del mensaje: en memoria, una fila o una celda pesa más que en
    /// el cable.
    fn count(&mut self, min: usize, max: usize) -> Result<usize, Bad> {
        let n = self.varint()?;
        if n > max as u64 {
            return Err(malformed(format!("{n} cosas pasan del tope de {max}")));
        }
        if n > (self.0.len() / min) as u64 {
            return Err(malformed(format!(
                "{n} cosas no caben en {} bytes",
                self.0.len()
            )));
        }
        Ok(n as usize)
    }

    fn cell(&mut self) -> Result<Cell, Bad> {
        let flags = self.flags(CELL_WIDTH | CELL_BG | CELL_SELECTED)?;
        let width = match flags & CELL_WIDTH {
            0 => Width::Narrow,
            1 => Width::Wide,
            2 => Width::Spacer,
            _ => return Err(malformed("una celda de ancho 3")),
        };
        let attrs = Attrs(self.u8()?);
        let fg = self.array()?;
        let bg = if flags & CELL_BG != 0 {
            Some(self.array()?)
        } else {
            None
        };
        let len = self.count(1, MAX_MSG)?;
        let text = std::str::from_utf8(self.take(len)?)
            .map_err(|_| malformed("una celda con texto que no es UTF-8"))?;
        Ok(Cell {
            text: text.into(),
            fg,
            bg,
            attrs,
            width,
            selected: flags & CELL_SELECTED != 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsStr;
    use std::fmt::Debug;
    use std::os::unix::ffi::OsStrExt;
    use std::time::{Duration, Instant};

    use proptest::collection::vec;
    use proptest::prelude::*;
    use tsuba_term::{BlockedKind, HUESO, RunState, Scroll};

    use super::*;

    const DOCS: &str = include_str!("../../../docs/sesiones.md");

    fn size() -> GridSize {
        GridSize {
            cols: 80,
            rows: 24,
            cell_w: 9,
            cell_h: 18,
        }
    }

    fn cell(text: &str, width: Width, bg: Option<[u8; 3]>, selected: bool) -> Cell {
        Cell {
            text: text.into(),
            fg: [0xcd, 0xc4, 0xba],
            bg,
            attrs: Attrs(Attrs::BOLD | Attrs::UNDERLINE),
            width,
            selected,
        }
    }

    fn frame() -> Frame {
        let row: Arc<[Cell]> = Arc::from(vec![
            cell("h", Width::Narrow, None, false),
            cell("字", Width::Wide, Some([1, 2, 3]), true),
            cell("", Width::Spacer, Some([1, 2, 3]), true),
            cell("👍🏽", Width::Wide, None, false),
            cell("", Width::Spacer, None, false),
        ]);
        Frame {
            rows: vec![(0, row.clone()), (23, row)],
            cursor: Some(Cursor {
                x: 2,
                y: 23,
                style: CursorStyle::Underline,
                blinking: true,
                wide: true,
            }),
            scrollbar: Scrollbar {
                total: 1024,
                offset: 1000,
                len: 24,
            },
            full: true,
            // Una con sus píxeles y otra que ya se mandó; la segunda subió y se ve a medias.
            imagenes: Some(vec![
                colocacion(9, Some(Arc::from(vec![7u8; 2 * 3 * 4])), 4, 0),
                colocacion(u64::MAX, None, -3, -1),
            ]),
        }
    }

    fn colocacion(generacion: u64, rgba: Option<Arc<[u8]>>, fila: i32, z: i32) -> Colocacion {
        Colocacion {
            imagen: Arc::new(Imagen {
                generacion,
                ancho: 2,
                alto: 3,
                rgba,
            }),
            col: 1,
            fila,
            ancho_px: 16,
            alto_px: 48,
            fuente: [0, 1, 2, 2],
            z,
        }
    }

    fn status() -> Event {
        Event::ProgramStatus {
            id: "s1".into(),
            app: "claude-code".into(),
            state: RunState::Blocked,
            kind: BlockedKind::Permission,
            progress: Some(40),
            title: "Bash".into(),
            message: "cargo test".into(),
        }
    }

    /// Un ejemplo de cada variante. El `match` sin comodín obliga a agregar aquí la variante nueva.
    fn to_session() -> Vec<ToSession> {
        let all = vec![
            ToSession::Hello {
                version: SESSION_VERSION,
            },
            ToSession::Spawn(Spawn {
                pane: 3,
                size: size(),
                palette: HUESO,
                cwd: Some("/Users/ana/Sites/tsuba".into()),
                program: Some(("claude".into(), vec!["--resume".into()])),
                env: vec![(
                    "TSUBA_STATE_DIR".into(),
                    "/Users/ana/.local/state/tsuba".into(),
                )],
            }),
            ToSession::Cmd {
                pane: 3,
                cmd: Cmd::Input(b"ls\r".to_vec()),
            },
            ToSession::Close { pane: 3 },
            ToSession::Detach,
            ToSession::KillAll,
            ToSession::SetPalette { palette: HUESO },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|m| match m {
                ToSession::Hello { .. } => 0,
                ToSession::Spawn(_) => 1,
                ToSession::Cmd { .. } => 2,
                ToSession::Close { .. } => 3,
                ToSession::Detach => 4,
                ToSession::KillAll => 5,
                ToSession::SetPalette { .. } => 6,
            })
            .collect();
        assert_eq!(seen.len(), 7);
        all
    }

    /// Un ejemplo de cada variante, como `to_session`.
    fn from_session() -> Vec<FromSession> {
        let all = vec![
            FromSession::Welcome(Welcome {
                version: SESSION_VERSION,
                sesion_pid: 4127,
                away_secs: 2520,
                panes: vec![PaneInfo {
                    pane: 3,
                    title: Some("claude".into()),
                    pwd: Some("/Users/ana/Sites/kiosko-api".into()),
                    program: Some("claude".into()),
                    cwd: Some("/Users/ana/Sites/kiosko-api".into()),
                    command: Some(vec!["claude".into(), "--resume".into()]),
                    exited: None,
                    news: true,
                    status: vec![status()],
                }],
                next_pane: 8,
            }),
            FromSession::Busy {
                reason: "Tsuba ya está abierta".into(),
            },
            FromSession::Frame {
                pane: 3,
                frame: frame(),
            },
            FromSession::Events {
                pane: 3,
                events: vec![Event::Title("vim".into()), Event::Bell, status()],
            },
            FromSession::Where {
                pane: 3,
                program: Some("cargo".into()),
                cwd: Some("/Users/ana/Sites/tsuba".into()),
                command: Some(vec!["cargo".into(), "test".into()]),
            },
            FromSession::Exited {
                pane: 3,
                code: Some(0),
            },
            FromSession::SpawnFailed {
                pane: 4,
                why: "no existe la carpeta".into(),
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|m| match m {
                FromSession::Welcome(_) => 0,
                FromSession::Busy { .. } => 1,
                FromSession::Frame { .. } => 2,
                FromSession::Events { .. } => 3,
                FromSession::Where { .. } => 4,
                FromSession::Exited { .. } => 5,
                FromSession::SpawnFailed { .. } => 6,
            })
            .collect();
        assert_eq!(seen.len(), 7);
        all
    }

    fn encoded(m: &impl Wire) -> Vec<u8> {
        let mut out = Vec::new();
        m.encode(&mut out);
        out
    }

    /// El nombre de la variante, sacado de su `Debug`.
    fn name(m: &impl Debug) -> String {
        format!("{m:?}")
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect()
    }

    #[test]
    fn every_message_round_trips() {
        for m in to_session() {
            assert_eq!(ToSession::decode(&encoded(&m)).unwrap(), m);
        }
        for m in from_session() {
            assert_eq!(FromSession::decode(&encoded(&m)).unwrap(), m);
        }
        // Por el socket, uno tras otro.
        let mut wire = Vec::new();
        for m in from_session() {
            write_msg(&mut wire, &m).unwrap();
        }
        let mut r = wire.as_slice();
        for m in from_session() {
            assert_eq!(read_msg::<FromSession>(&mut r).unwrap(), m);
        }
        assert!(
            matches!(read_msg::<FromSession>(&mut r), Err(Bad::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof)
        );
        // Los `Cmd` de hoy, con sus tipos de adentro.
        for cmd in [
            Cmd::Resize(size()),
            Cmd::Paste {
                text: "a\nb".into(),
                force: false,
            },
            Cmd::Scroll(Scroll::Pages(-2)),
            Cmd::Activate,
        ] {
            let m = ToSession::Cmd { pane: 9, cmd };
            assert_eq!(ToSession::decode(&encoded(&m)).unwrap(), m);
        }
    }

    fn any_cell() -> impl Strategy<Value = Cell> {
        let text = prop_oneof![
            prop::sample::select(vec!["", " ", "a", "ñ", "字", "👍🏽", "e\u{301}", "🇲🇽"])
                .prop_map(String::from),
            any::<String>(),
        ];
        let width = prop::sample::select(vec![Width::Narrow, Width::Wide, Width::Spacer]);
        (
            text,
            any::<[u8; 3]>(),
            proptest::option::of(any::<[u8; 3]>()),
            any::<u8>(),
            width,
            any::<bool>(),
        )
            .prop_map(|(text, fg, bg, attrs, width, selected)| Cell {
                text: text.as_str().into(),
                fg,
                bg,
                attrs: Attrs(attrs),
                width,
                selected,
            })
    }

    fn any_frame() -> impl Strategy<Value = Frame> {
        let style = prop::sample::select(vec![
            CursorStyle::Bar,
            CursorStyle::Block,
            CursorStyle::Underline,
            CursorStyle::Hollow,
        ]);
        let cursor = proptest::option::of(
            (
                any::<u16>(),
                any::<u16>(),
                style,
                any::<bool>(),
                any::<bool>(),
            )
                .prop_map(|(x, y, style, blinking, wide)| Cursor {
                    x,
                    y,
                    style,
                    blinking,
                    wide,
                }),
        );
        let rows = vec(
            (0..FRAME_ROWS_MAX as u16, vec(any_cell(), 0..12)).prop_map(|(y, c)| (y, Arc::from(c))),
            0..8,
        );
        let imagenes = proptest::option::of(vec(
            (
                any::<u64>(),
                any::<bool>(),
                any::<(i32, i32, i32)>(),
                any::<[u32; 4]>(),
            )
                .prop_map(|(generacion, con, (col, fila, z), fuente)| Colocacion {
                    col,
                    fuente,
                    ..colocacion(
                        generacion,
                        con.then(|| Arc::from(vec![generacion as u8; 2 * 3 * 4])),
                        fila,
                        z,
                    )
                }),
            0..4,
        ));
        (rows, cursor, any::<[u64; 3]>(), any::<bool>(), imagenes).prop_map(
            |(rows, cursor, [total, offset, len], full, imagenes)| Frame {
                rows,
                cursor,
                scrollbar: Scrollbar { total, offset, len },
                full,
                imagenes,
            },
        )
    }

    proptest! {
        #[test]
        fn frames_round_trip_in_binary(pane in any::<u64>(), frame in any_frame()) {
            let m = FromSession::Frame { pane, frame };
            prop_assert_eq!(FromSession::decode(&encoded(&m)).unwrap(), m.clone());
            let mut wire = Vec::new();
            write_msg(&mut wire, &m).unwrap();
            prop_assert_eq!(read_msg::<FromSession>(&mut wire.as_slice()).unwrap(), m);
        }
    }

    /// Una pantalla de 200×60 sin una celda vacía: texto, fondo y atributos en todas, y caracteres anchos.
    fn full_frame() -> Frame {
        let row: Vec<Cell> = (0..200)
            .map(|x| match x % 4 {
                0 => cell("a", Width::Narrow, Some([40, 44, 52]), false),
                1 => cell("ñ", Width::Narrow, Some([40, 44, 52]), true),
                2 => cell("字", Width::Wide, Some([40, 44, 52]), false),
                _ => cell("", Width::Spacer, Some([40, 44, 52]), false),
            })
            .collect();
        let row: Arc<[Cell]> = Arc::from(row);
        Frame {
            rows: (0..60).map(|y| (y, row.clone())).collect(),
            imagenes: None,
            ..frame()
        }
    }

    #[test]
    fn a_full_frame_is_small_and_fast() {
        let m = FromSession::Frame {
            pane: 3,
            frame: full_frame(),
        };
        let bytes = encoded(&m).len();
        assert!(bytes <= 200_000, "una pantalla llena pesa {bytes} bytes");
        // El mejor de tres: otra prueba corriendo al mismo tiempo no la hace fallar.
        let best = (0..3)
            .map(|_| {
                let t = Instant::now();
                for _ in 0..100 {
                    let back = FromSession::decode(&encoded(&m)).unwrap();
                    std::hint::black_box(back);
                }
                t.elapsed()
            })
            .min()
            .unwrap();
        // Sin optimizar, y en las máquinas chicas de GitHub, tarda varias veces más.
        let tope = Duration::from_secs(if cfg!(debug_assertions) { 10 } else { 1 });
        assert!(best < tope, "100 vueltas tardaron {best:?}");
    }

    /// Da el encabezado y falla si alguien lee más.
    struct OnlyHead([u8; 4], usize);

    impl Read for OnlyHead {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert!(
                self.1 < 4,
                "se leyó el cuerpo de un mensaje demasiado largo"
            );
            let n = buf.len().min(4 - self.1);
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }

    fn framed(b: &[u8]) -> Vec<u8> {
        let mut out = (b.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(b);
        out
    }

    #[test]
    fn bad_input_never_panics() {
        for len in [MAX_MSG + 1, u32::MAX as usize] {
            let mut r = OnlyHead((len as u32).to_le_bytes(), 0);
            assert!(matches!(read_msg::<ToSession>(&mut r), Err(Bad::TooLong(n)) if n == len));
        }
        // Lo que no se puede leer.
        let malformed: Vec<Vec<u8>> = vec![
            vec![],
            vec![0x00],
            vec![0x7f, b'{', b'}'],
            b"\x03{\"pane\":3,".to_vec(),
            b"\x03{\"pane\":3}".to_vec(),
            b"\x01{\"version\":\"uno\"}".to_vec(),
            b"\x05{}".to_vec(),
        ];
        for b in &malformed {
            assert!(
                matches!(ToSession::decode(b), Err(Bad::Malformed(_))),
                "{b:?}"
            );
        }
        // Cada mensaje cortado en cada punto, y con un byte de más.
        for m in from_session() {
            let full = encoded(&m);
            for cut in 0..full.len() {
                assert!(
                    matches!(FromSession::decode(&full[..cut]), Err(Bad::Malformed(_))),
                    "{} cortado en {cut}",
                    name(&m)
                );
            }
            let mut more = full.clone();
            more.push(0);
            assert!(matches!(FromSession::decode(&more), Err(Bad::Malformed(_))));
        }
        // Un mensaje de un lado no se lee como del otro.
        for m in to_session() {
            assert!(matches!(
                FromSession::decode(&encoded(&m)),
                Err(Bad::Malformed(_))
            ));
        }
        // Una pantalla con una celda imposible: la última, sin imágenes detrás.
        let mut f = encoded(&FromSession::Frame {
            pane: 3,
            frame: Frame {
                imagenes: None,
                ..frame()
            },
        });
        let flags = f.len() - 6;
        f[flags] = 0xff;
        assert!(matches!(FromSession::decode(&f), Err(Bad::Malformed(_))));
        // Bytes al azar, en el cuerpo de cada tipo.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for kind in 0..=255u8 {
            for _ in 0..64 {
                let len = (seed % 64) as usize;
                let mut b = vec![kind];
                for _ in 0..len {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    b.push(seed as u8);
                }
                let _ = ToSession::decode(&b);
                let _ = FromSession::decode(&b);
            }
        }
        // Por el socket: un cuerpo que se corta es malformado; nada antes del largo es que el otro se fue.
        let mut wire = framed(&encoded(&ToSession::Detach));
        wire.extend_from_slice(&framed(&encoded(&ToSession::KillAll))[..4]);
        let mut r = wire.as_slice();
        assert_eq!(read_msg::<ToSession>(&mut r).unwrap(), ToSession::Detach);
        assert!(matches!(
            read_msg::<ToSession>(&mut r),
            Err(Bad::Malformed(_))
        ));
        // Una ruta que no es UTF-8 se escribe igual, con � en lo que no se lee.
        let odd = FromSession::Where {
            pane: 3,
            program: None,
            cwd: Some(OsStr::from_bytes(b"/tmp/\xff").into()),
            command: None,
        };
        assert_eq!(
            FromSession::decode(&encoded(&odd)).unwrap(),
            FromSession::Where {
                pane: 3,
                program: None,
                cwd: Some("/tmp/\u{fffd}".into()),
                command: None,
            }
        );
        // Lo que no cabe ni se escribe.
        let huge = ToSession::Cmd {
            pane: 3,
            cmd: Cmd::Paste {
                text: "a".repeat(MAX_MSG),
                force: false,
            },
        };
        let mut sink = Vec::new();
        assert!(write_msg(&mut sink, &huge).is_err());
        assert!(sink.is_empty());
    }

    /// Un `Frame` con `rows` filas vacías y `cells` celdas de una sola fila, sin lo demás.
    fn frame_body(rows: u64, cells: u64) -> Vec<u8> {
        let mut b = vec![FRAME];
        b.extend_from_slice(&3u64.to_le_bytes());
        b.push(0);
        b.extend_from_slice(&[0; 24]);
        varint(&mut b, rows + u64::from(cells > 0));
        for _ in 0..rows {
            b.extend_from_slice(&0u16.to_le_bytes());
            varint(&mut b, 0);
        }
        if cells > 0 {
            b.extend_from_slice(&0u16.to_le_bytes());
            varint(&mut b, cells);
            for _ in 0..cells {
                b.extend_from_slice(&[0, 0, 1, 2, 3, 0]);
            }
        }
        b
    }

    #[test]
    fn a_huge_frame_is_refused() {
        // Un mensaje válido de 16 MiB con filas vacías: cada una ocupa 3 bytes en el cable y unos 24 en memoria.
        // Antes de leerlo, el tope de filas lo rechaza (M1.1).
        let rows = (MAX_MSG / MIN_ROW) as u64 - 64;
        assert!(matches!(
            FromSession::decode(&frame_body(rows, 0)),
            Err(Bad::Malformed(_))
        ));
        // Una fila más ancha que el tope.
        assert!(matches!(
            FromSession::decode(&frame_body(0, FRAME_COLS_MAX as u64 + 1)),
            Err(Bad::Malformed(_))
        ));
        // Una fila fuera de la pantalla más grande.
        let mut f = frame();
        f.rows[1].0 = FRAME_ROWS_MAX as u16;
        assert!(matches!(
            FromSession::decode(&encoded(&FromSession::Frame { pane: 3, frame: f })),
            Err(Bad::Malformed(_))
        ));
        // Lo más grande que sí cabe.
        let wide = frame_body(FRAME_ROWS_MAX as u64 - 1, FRAME_COLS_MAX as u64);
        assert!(FromSession::decode(&wide).is_ok());
    }

    #[test]
    fn the_greeting_never_changes() {
        // El saludo de la app, byte por byte: igual en todas las versiones (cambia solo el número).
        let mut wire = Vec::new();
        write_msg(&mut wire, &ToSession::Hello { version: 2 }).unwrap();
        assert_eq!(wire, b"\x0e\x00\x00\x00\x01{\"version\":2}");
        // Un saludo de otra versión se reconoce, de un lado y del otro.
        assert!(matches!(
            ToSession::decode(b"\x01{\"version\":1}"),
            Err(Bad::Version(1))
        ));
        // Un `Welcome` de otra versión puede traer otros campos: basta con `version`.
        let other =
            b"\x81{\"version\":3,\"sesion_pid\":4127,\"panes\":[{\"id\":\"x\"}],\"nuevo\":true}";
        assert!(matches!(FromSession::decode(other), Err(Bad::Version(3))));
        // Las claves que no cambian, en el `Welcome` de esta versión.
        let ours = encoded(&from_session()[0]);
        assert_eq!(ours[0], 0x81);
        let v: serde_json::Value = serde_json::from_slice(&ours[1..]).unwrap();
        assert_eq!(v["version"], SESSION_VERSION);
        assert_eq!(v["sesion_pid"], 4127);
        assert!(v["panes"].is_array());
        assert_eq!(
            encoded(&FromSession::Busy { reason: "x".into() }),
            b"\x82{\"reason\":\"x\"}"
        );
    }

    #[test]
    fn a_welcome_without_next_pane_reads_as_zero() {
        // `next_pane` no es de las claves que no cambian (Ruling R39): sin ella, se lee igual.
        let body = format!(
            r#"{{"version":{SESSION_VERSION},"sesion_pid":4127,"away_secs":0,"panes":[]}}"#
        );
        let mut b = vec![WELCOME];
        b.extend_from_slice(body.as_bytes());
        let Ok(FromSession::Welcome(w)) = FromSession::decode(&b) else {
            panic!("no se leyó");
        };
        assert_eq!(w.next_pane, 0);
    }

    #[test]
    fn a_where_without_command_still_reads() {
        // El `Where` y el `PaneInfo` de un `tsuba-sesion` anterior no traen `command`: se leen con `None`, sin subir
        // `SESSION_VERSION`.
        let mut b = vec![WHERE];
        b.extend_from_slice(br#"{"pane":3,"program":"cargo","cwd":"/x"}"#);
        assert_eq!(
            FromSession::decode(&b).unwrap(),
            FromSession::Where {
                pane: 3,
                program: Some("cargo".into()),
                cwd: Some("/x".into()),
                command: None,
            }
        );
        let body = format!(
            r#"{{"version":{SESSION_VERSION},"sesion_pid":4127,"away_secs":0,"panes":[{{"pane":3,"title":null,"pwd":null,"program":"cargo","cwd":"/x","exited":null,"news":false,"status":[]}}]}}"#
        );
        let mut b = vec![WELCOME];
        b.extend_from_slice(body.as_bytes());
        let Ok(FromSession::Welcome(w)) = FromSession::decode(&b) else {
            panic!("no se leyó");
        };
        assert_eq!(w.panes[0].program.as_deref(), Some("cargo"));
        assert_eq!(w.panes[0].command, None);
    }

    /// `**`Nombre`** · tipo `0xNN`.` → el nombre y el byte.
    fn heading(line: &str) -> Option<(String, u8)> {
        let rest = line.strip_prefix("**`")?;
        let (name, rest) = rest.split_once("`**")?;
        let hex = rest.split_once("tipo `0x")?.1.get(..2)?;
        Some((name.to_string(), u8::from_str_radix(hex, 16).ok()?))
    }

    #[test]
    fn the_docs_show_every_message() {
        // Cada mensaje de la doc, con su tipo; cada ejemplo en JSON se lee como el mensaje que lo precede.
        let mut documented = BTreeSet::new();
        let mut current: Option<(String, u8)> = None;
        let mut lines = DOCS.lines();
        while let Some(line) = lines.next() {
            if let Some(h) = heading(line) {
                documented.insert(h.clone());
                current = Some(h);
            } else if line == "```json" {
                let (want, kind) = current.clone().expect("un ejemplo sin mensaje");
                let body = lines.next().unwrap();
                let mut b = vec![kind];
                b.extend_from_slice(body.as_bytes());
                let got = match (ToSession::decode(&b), FromSession::decode(&b)) {
                    (Ok(m), _) => name(&m),
                    (_, Ok(m)) => name(&m),
                    (Err(a), Err(e)) => {
                        panic!("la doc tiene un ejemplo que no se lee: {body}\n{a:?}\n{e:?}")
                    }
                };
                assert_eq!(got, want, "el ejemplo de {want} se lee como {got}");
            }
        }
        let to = to_session().into_iter().map(|m| (name(&m), encoded(&m)[0]));
        let from = from_session()
            .into_iter()
            .map(|m| (name(&m), encoded(&m)[0]));
        for (n, kind) in to.chain(from) {
            assert!(
                documented.contains(&(n.clone(), kind)),
                "la doc no muestra {n} con su tipo 0x{kind:02x}"
            );
        }
    }

    #[test]
    fn an_image_that_lies_about_its_size_is_rejected() {
        let m = FromSession::Frame {
            pane: 1,
            frame: Frame {
                imagenes: Some(vec![colocacion(1, Some(Arc::from(vec![0u8; 24])), 0, 0)]),
                ..frame()
            },
        };
        let mut bytes = encoded(&m);
        // Le quita el último píxel: los 24 bytes de 2×3 ya no están.
        bytes.truncate(bytes.len() - 4);
        assert!(FromSession::decode(&bytes).is_err());
    }
}
