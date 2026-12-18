//! Callbacks de libghostty: respuestas al PTY y eventos para la interfaz.
//!
//! Corren dentro de `ghostty_terminal_vt_write` (o de un resize), en el hilo del panel. Escriben en
//! `Effects` y, a lo más, leen el terminal con `ghostty_terminal_get`: nunca le escriben
//! (terminal.h:79-84).

use std::ffi::c_void;
use std::path::PathBuf;
use std::{ptr, slice};

use serde::{Deserialize, Serialize};
use tsuba_plugin::{BlockedKind, RunState};

use crate::ffi;
use crate::vt::{GridSize, VtError, check};

/// Lo que el terminal le avisa a la interfaz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Title(String),
    Pwd(PathBuf),
    Bell,
    Clipboard(String),
    /// El texto de la selección que pidió `Cmd::Copy`; solo llega si había texto.
    Copied(String),
    /// Un `Cmd::Paste` sin `force` que podría inyectar órdenes; no se escribió nada. Trae el
    /// texto para que la app pregunte y, si la persona confirma, lo vuelva a mandar con `force`.
    PasteRejected(String),
    /// OSC 7501: qué hace el programa. `id` vacío es el registro raíz; `app` es el programa que lo
    /// manda, como `"claude-code"`. `kind` es `None` fuera de `Blocked`, y `progress` va de 0 a 100.
    ProgramStatus {
        id: String,
        app: String,
        state: RunState,
        kind: BlockedKind,
        progress: Option<u8>,
        title: String,
        message: String,
    },
    /// OSC 7501 `state=clear`: borra ese id y los que cuelgan de él; id vacío = todos.
    ProgramStatusClear {
        id: String,
    },
    /// OSC 9 y OSC 777. El título va vacío si el protocolo no lo trae.
    Notify {
        title: String,
        body: String,
    },
    /// OSC 133;D: terminó un comando, con su código si la shell lo mandó.
    CommandEnd {
        exit: Option<i32>,
    },
}

/// Lo que respondemos a XTVERSION (CSI > q).
const XTVERSION: &str = concat!("tsuba ", env!("CARGO_PKG_VERSION"));

/// Un título más largo se corta: nadie lo ve completo y un programa podría mandar megas. Lo mismo los textos de
/// OSC 7501 y de los avisos.
const TITLE_MAX_CHARS: usize = 256;

/// Los eventos que caben en una tanda y los que pueden esperar a la app sin leer. De los que pasan, solo se rescata el
/// último estado (`keep_last`): una salida cualquiera (un `cat` de un archivo) no puede llenar la memoria con avisos.
pub(crate) const EVENTS_CAP: usize = 1024;

/// Lo más que se rescata pasado el tope (`keep_last`).
pub(crate) const RESCUED_MAX: usize = 64;

/// Pasado el tope, guarda en `rescued` lo que dice cómo quedó el panel, para que una avalancha no se lleve justo el
/// último «te espera» o «terminó»: el último `Title`, el último `Pwd`, el último `ProgramStatus` de cada id, los
/// `ProgramStatusClear` que siguen valiendo, el último `CommandEnd` (con él la app cierra los estados del comando) y
/// el último `Notify` (con él termina Codex si no tiene rollout). Lo demás se pierde (`worth_keeping`). Cada uno va al
/// final, así lo rescatado conserva su orden. Con más de `RESCUED_MAX` se va el estado o borrado más viejo: con tantos
/// ids distintos, alguno puede volver a su valor de antes de la avalancha.
pub(crate) fn keep_last(rescued: &mut Vec<Event>, event: Event) {
    match &event {
        Event::Title(_) => rescued.retain(|e| !matches!(e, Event::Title(_))),
        Event::Pwd(_) => rescued.retain(|e| !matches!(e, Event::Pwd(_))),
        Event::CommandEnd { .. } => rescued.retain(|e| !matches!(e, Event::CommandEnd { .. })),
        Event::Notify { .. } => rescued.retain(|e| !matches!(e, Event::Notify { .. })),
        // Solo el estado anterior del mismo id: un borrado de antes sigue valiendo para los que cuelgan de él.
        Event::ProgramStatus { id, .. } => {
            rescued.retain(|e| !matches!(e, Event::ProgramStatus { id: other, .. } if other == id))
        }
        // Lo que este borrado cubre ya no hace falta: ni los estados ni los borrados de ese id o de los que
        // cuelgan de él.
        Event::ProgramStatusClear { id } => rescued.retain(|e| {
            let covered = match e {
                Event::ProgramStatus { id: other, .. }
                | Event::ProgramStatusClear { id: other } => under(other, id),
                _ => false,
            };
            !covered
        }),
        _ => return,
    }
    debug_assert!(worth_keeping(&event));
    rescued.push(event);
    if rescued.len() > RESCUED_MAX
        && let Some(oldest) = rescued.iter().position(|e| status_id(e).is_some())
    {
        rescued.remove(oldest);
    }
}

/// Si `event` dice algo de cómo quedó el panel y se rescata pasado el tope (`keep_last`).
fn worth_keeping(event: &Event) -> bool {
    matches!(
        event,
        Event::Title(_)
            | Event::Pwd(_)
            | Event::CommandEnd { .. }
            | Event::Notify { .. }
            | Event::ProgramStatus { .. }
            | Event::ProgramStatusClear { .. }
    )
}

/// El id de un estado o de un borrado.
fn status_id(event: &Event) -> Option<&String> {
    match event {
        Event::ProgramStatus { id, .. } | Event::ProgramStatusClear { id } => Some(id),
        _ => None,
    }
}

/// Si `id` es `of` o cuelga de él (`of/…`), como lo borra la app. El vacío los cubre a todos.
fn under(id: &str, of: &str) -> bool {
    of.is_empty()
        || id
            .strip_prefix(of)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// El userdata de los callbacks. `Vt` es su dueño y lo mantiene en el mismo lugar del heap.
pub(crate) struct Effects {
    /// Respuestas pendientes para el PTY, en el orden en que llegaron.
    pub(crate) pty: Vec<u8>,
    pub(crate) events: Vec<Event>,
    /// El tamaño que contesta SIZE; `Vt::resize` lo mantiene al día.
    pub(crate) size: GridSize,
    /// Modo 2026 activo.
    pub(crate) held: bool,
}

impl Effects {
    pub(crate) fn new(size: GridSize) -> Effects {
        Effects {
            pty: Vec::new(),
            events: Vec::new(),
            size,
            held: false,
        }
    }

    /// Agrega `event`. Pasados `EVENTS_CAP` en la tanda, solo rescata el último estado (`keep_last`), detrás de los
    /// demás. Una campana justo detrás de otra no agrega nada: un archivo con megas de BEL sería un evento por byte.
    pub(crate) fn push(&mut self, event: Event) {
        if event == Event::Bell && self.events.last() == Some(&Event::Bell) {
            return;
        }
        if self.events.len() < EVENTS_CAP {
            self.events.push(event);
            return;
        }
        // Antes de mover nada: con megas de BEL esto corre por cada byte.
        if !worth_keeping(&event) {
            return;
        }
        let mut rescued = self.events.split_off(EVENTS_CAP);
        keep_last(&mut rescued, event);
        self.events.append(&mut rescued);
    }
}

/// Instala el userdata y los callbacks. `CLIPBOARD_READ` no se instala (un programa no lee el
/// portapapeles) y `OPT_TITLE_REPORT` se queda apagado como viene (CSI 21 t permite inyectar).
///
/// # Safety
/// `effects` tiene que seguir válido y sin moverse mientras viva `terminal`.
pub(crate) unsafe fn install(
    terminal: ffi::GhosttyTerminal,
    effects: *mut Effects,
) -> Result<(), VtError> {
    let callbacks: [(i32, *const c_void); 12] = [
        (
            ffi::GHOSTTY_TERMINAL_OPT_WRITE_PTY,
            write_pty as *const c_void,
        ),
        (ffi::GHOSTTY_TERMINAL_OPT_BELL, bell as *const c_void),
        (
            ffi::GHOSTTY_TERMINAL_OPT_XTVERSION,
            xtversion as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_TITLE_CHANGED,
            title_changed as *const c_void,
        ),
        (ffi::GHOSTTY_TERMINAL_OPT_SIZE, size as *const c_void),
        (
            ffi::GHOSTTY_TERMINAL_OPT_DEVICE_ATTRIBUTES,
            device_attributes as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_PWD_CHANGED,
            pwd_changed as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE,
            clipboard_write as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_RENDER_HOLD,
            render_hold as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_DESKTOP_NOTIFICATION,
            desktop_notification as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_PROGRAM_STATUS,
            program_status as *const c_void,
        ),
        (
            ffi::GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT,
            semantic_prompt as *const c_void,
        ),
    ];
    unsafe {
        // El userdata va primero: ningún callback debe correr sin él.
        check(ffi::ghostty_terminal_set(
            terminal,
            ffi::GHOSTTY_TERMINAL_OPT_USERDATA,
            effects.cast_const().cast(),
        ))?;
        for (option, callback) in callbacks {
            check(ffi::ghostty_terminal_set(terminal, option, callback))?;
        }
    }
    Ok(())
}

/// # Safety
/// `userdata` es el `*mut Effects` de `install` y no hay otra referencia viva a él.
unsafe fn effects<'a>(userdata: *mut c_void) -> &'a mut Effects {
    unsafe { &mut *userdata.cast::<Effects>() }
}

/// Bytes de una `GhosttyString` prestada. Con largo 0 el puntero puede no valer nada.
///
/// # Safety
/// `s` apunta a `s.len` bytes válidos mientras dure el préstamo.
unsafe fn bytes<'a>(s: &ffi::GhosttyString) -> &'a [u8] {
    if s.len == 0 || s.ptr.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(s.ptr, s.len) }
    }
}

unsafe extern "C" fn write_pty(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    data: *const u8,
    len: usize,
) {
    if data.is_null() || len == 0 {
        return;
    }
    // `data` solo vale durante la llamada: se copia.
    unsafe {
        effects(userdata)
            .pty
            .extend_from_slice(slice::from_raw_parts(data, len))
    }
}

unsafe extern "C" fn bell(_: ffi::GhosttyTerminal, userdata: *mut c_void) {
    unsafe { effects(userdata).push(Event::Bell) }
}

unsafe extern "C" fn xtversion(_: ffi::GhosttyTerminal, _: *mut c_void) -> ffi::GhosttyString {
    ffi::GhosttyString {
        ptr: XTVERSION.as_ptr(),
        len: XTVERSION.len(),
    }
}

// El título y la carpeta se leen dentro del callback, para que el evento quede en orden con la
// campana y el portapapeles, y para no perder un título cuando llegan dos en la misma escritura.
// `ghostty_terminal_get` solo lee: terminal.h prohíbe únicamente `vt_write` desde un callback. Para
// el pwd, terminal.h pide leerlo justo aquí; para el título, libghostty lo guarda antes de
// avisar (`setTitle` y luego el callback, stream_terminal.zig:1876-1879).

unsafe extern "C" fn title_changed(terminal: ffi::GhosttyTerminal, userdata: *mut c_void) {
    let title = cap_text(unsafe { terminal_string(terminal, ffi::GHOSTTY_TERMINAL_DATA_TITLE) });
    unsafe { effects(userdata).push(Event::Title(title)) }
}

unsafe extern "C" fn pwd_changed(terminal: ffi::GhosttyTerminal, userdata: *mut c_void) {
    // Vacío o sin decodificar no avisa: decode_file_uri devuelve None para los dos.
    let uri = unsafe { terminal_string(terminal, ffi::GHOSTTY_TERMINAL_DATA_PWD) };
    if let Some(pwd) = decode_file_uri(uri) {
        unsafe { effects(userdata).push(Event::Pwd(pwd)) }
    }
}

unsafe extern "C" fn size(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    out: *mut ffi::GhosttySizeReportSize,
) -> bool {
    let size = unsafe { effects(userdata).size };
    unsafe {
        out.write(ffi::GhosttySizeReportSize {
            rows: size.rows,
            columns: size.cols,
            cell_width: size.cell_w,
            cell_height: size.cell_h,
        });
    }
    true
}

/// Primario: VT220 (nivel 62) con color ANSI (22). Secundario: `1;10;0`.
unsafe extern "C" fn device_attributes(
    _: ffi::GhosttyTerminal,
    _: *mut c_void,
    out: *mut ffi::GhosttyDeviceAttributes,
) -> bool {
    let mut features = [0; 64];
    features[0] = ffi::GHOSTTY_DA_FEATURE_ANSI_COLOR;
    unsafe {
        out.write(ffi::GhosttyDeviceAttributes {
            primary: ffi::GhosttyDeviceAttributesPrimary {
                conformance_level: ffi::GHOSTTY_DA_CONFORMANCE_LEVEL_2,
                features,
                num_features: 1,
            },
            secondary: ffi::GhosttyDeviceAttributesSecondary {
                device_type: ffi::GHOSTTY_DA_DEVICE_TYPE_VT220,
                firmware_version: 10,
                rom_cartridge: 0,
            },
            tertiary: ffi::GhosttyDeviceAttributesTertiary { unit_id: 0 },
        });
    }
    true
}

unsafe extern "C" fn render_hold(_: ffi::GhosttyTerminal, userdata: *mut c_void, held: bool) {
    unsafe { effects(userdata).held = held }
}

/// OSC 52 y compañía. Es síncrono: hay que contestar antes de volver o cuenta como negado.
unsafe extern "C" fn clipboard_write(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    write: *const ffi::GhosttyClipboardWrite,
) {
    let write = unsafe { &*write };
    // Una struct más chica es de otra versión: no se sabe qué campos trae, así que se niega.
    if write.size < size_of::<ffi::GhosttyClipboardWrite>() {
        return;
    }
    let Some(reply) = write.reply else { return };
    let result = match unsafe { clipboard_text(write) } {
        Ok(text) => {
            unsafe { effects(userdata).push(Event::Clipboard(text)) };
            ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_SUCCESS
        }
        Err(result) => result,
    };
    let answer = ffi::GhosttyClipboardWriteReply {
        size: size_of::<ffi::GhosttyClipboardWriteReply>(),
        result,
        remember: false,
    };
    unsafe { reply(write, &raw const answer) }
}

// Estos tres reciben structs con tamaño: una más chica es de otra versión y se ignora, como en el
// portapapeles. Las cadenas son prestadas y se copian ya cortadas a `TITLE_MAX_CHARS`.

unsafe extern "C" fn desktop_notification(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    notification: *const ffi::GhosttyTerminalDesktopNotification,
) {
    let n = unsafe { &*notification };
    if n.size < size_of::<ffi::GhosttyTerminalDesktopNotification>() {
        return;
    }
    let event = Event::Notify {
        title: cap_text(unsafe { bytes(&n.title) }),
        body: cap_text(unsafe { bytes(&n.body) }),
    };
    unsafe { effects(userdata).push(event) }
}

/// OSC 7501. Con este callback y `write_pty` instalados, libghostty contesta solo la pregunta
/// `OSC 7501;?` (terminal.h:2510-2524).
unsafe extern "C" fn program_status(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    report: *const ffi::GhosttyTerminalProgramStatus,
) {
    let r = unsafe { &*report };
    if r.size < size_of::<ffi::GhosttyTerminalProgramStatus>() {
        return;
    }
    let id = cap_text(unsafe { bytes(&r.id) });
    let state = match r.state {
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_IDLE => RunState::Idle,
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_WORKING => RunState::Working,
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_DONE => RunState::Done,
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_BLOCKED => RunState::Blocked,
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_ERROR => RunState::Error,
        ffi::GHOSTTY_PROGRAM_STATUS_STATE_CLEAR => {
            unsafe { effects(userdata).push(Event::ProgramStatusClear { id }) };
            return;
        }
        // Un estado de una versión más nueva: no se adivina qué es.
        _ => return,
    };
    let kind = match r.kind {
        ffi::GHOSTTY_PROGRAM_STATUS_KIND_PERMISSION => BlockedKind::Permission,
        ffi::GHOSTTY_PROGRAM_STATUS_KIND_QUESTION => BlockedKind::Question,
        ffi::GHOSTTY_PROGRAM_STATUS_KIND_AUTH => BlockedKind::Auth,
        _ => BlockedKind::None,
    };
    let event = Event::ProgramStatus {
        id,
        app: cap_text(unsafe { bytes(&r.app) }),
        state,
        kind,
        progress: u8::try_from(r.progress).ok().filter(|p| *p <= 100),
        title: cap_text(unsafe { bytes(&r.title) }),
        message: cap_text(unsafe { bytes(&r.message) }),
    };
    unsafe { effects(userdata).push(event) }
}

/// OSC 133. Solo avisa el fin de un comando; los otros pasos no los usa nadie todavía.
unsafe extern "C" fn semantic_prompt(
    _: ffi::GhosttyTerminal,
    userdata: *mut c_void,
    event: *const ffi::GhosttyTerminalSemanticPrompt,
) {
    let e = unsafe { &*event };
    if e.size < size_of::<ffi::GhosttyTerminalSemanticPrompt>()
        || e.kind != ffi::GHOSTTY_SEMANTIC_PROMPT_COMMAND_END
    {
        return;
    }
    let exit = e.has_exit_code.then_some(e.exit_code);
    unsafe { effects(userdata).push(Event::CommandEnd { exit }) }
}

/// Solo el portapapeles estándar y texto plano (o sin mime). Vaciarlo tampoco se permite.
///
/// # Safety
/// `write` viene de libghostty y sigue en su callback.
unsafe fn clipboard_text(write: &ffi::GhosttyClipboardWrite) -> Result<String, i32> {
    if write.location != ffi::GHOSTTY_CLIPBOARD_LOCATION_STANDARD
        || write.contents_len == 0
        || write.contents.is_null()
    {
        return Err(ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED);
    }
    let contents = unsafe { slice::from_raw_parts(write.contents, write.contents_len) };
    let content = contents
        .iter()
        .find(|c| {
            let mime = unsafe { bytes(&c.mime) };
            mime.is_empty() || mime == b"text/plain"
        })
        .ok_or(ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED)?;
    String::from_utf8(unsafe { bytes(&content.data) }.to_vec())
        .map_err(|_| ffi::GHOSTTY_CLIPBOARD_WRITE_RESULT_INVALID_DATA)
}

/// Lee una cadena del terminal (`DATA_TITLE`, `DATA_PWD`). Vale hasta la siguiente llamada que lo
/// modifique, por eso queda atada al préstamo del terminal.
///
/// # Safety
/// `terminal` es válido y nadie lo modifica mientras viva el resultado.
pub(crate) unsafe fn terminal_string<'a>(terminal: ffi::GhosttyTerminal, data: i32) -> &'a [u8] {
    let mut s = ffi::GhosttyString {
        ptr: ptr::null(),
        len: 0,
    };
    unsafe {
        if ffi::ghostty_terminal_get(terminal, data, (&raw mut s).cast()) != ffi::GHOSTTY_SUCCESS {
            return &[];
        }
        bytes(&s)
    }
}

/// Un texto del programa, cortado a `TITLE_MAX_CHARS` caracteres. Lo que no es UTF-8 queda como U+FFFD.
/// El tabulador, los saltos de línea y los separadores de línea y de párrafo (U+2028, U+2029) pasan a
/// espacio; los demás controles (C0, DEL, C1) y los invisibles se quitan antes de cortar, para que no
/// cuenten en el tope.
pub(crate) fn cap_text(raw: &[u8]) -> String {
    // Se convierte entero: lo que llega ya cabe en el búfer de OSC de libghostty (2048 bytes, osc.zig:361;
    // ver `title_is_capped`), y cortar antes dejaría que los invisibles gasten el tope o partiría un carácter.
    // Un ZWJ o ZWNJ solo se queda tras un carácter visible, como en `vista` de `crates/tsuba/src/notice.rs`: suelto
    // no gasta el tope, y una tira de ellos queda en uno.
    let mut tras_visible = false;
    String::from_utf8_lossy(raw)
        .chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .filter(|&c| !c.is_control() && !es_invisible(c))
        .filter(|&c| {
            let une = matches!(c, '\u{200C}' | '\u{200D}');
            let pasa = !une || tras_visible;
            if pasa {
                tras_visible = !une && !c.is_whitespace();
            }
            pasa
        })
        .take(TITLE_MAX_CHARS)
        .collect()
}

/// Los de formato que `char::is_control` deja pasar (dirección, separadores, ancho cero, BOM): la misma
/// lista que `es_invisible` de `crates/tsuba/src/notice.rs`, copiada a propósito. El ZWNJ y el ZWJ se quedan,
/// para que los emoji compuestos no salgan partidos.
fn es_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Ruta de un URI `file://` de OSC 7 si viene de esta máquina (ver `decode_file_uri_on`).
pub(crate) fn decode_file_uri(uri: &[u8]) -> Option<PathBuf> {
    decode_file_uri_on(uri, &this_host())
}

/// Nombre de esta máquina, leído en cada OSC 7 y sin guardarlo: en macOS, sin un HostName fijo, cambia
/// con la red, y las shells nuevas mandan el nombre nuevo. Si `gethostname` falla o no es UTF-8,
/// vacío: entonces solo cuentan el host vacío y `localhost`.
fn this_host() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: el búfer es nuestro y le pasamos su largo; gethostname no escribe más allá.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return String::new();
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..len].to_vec()).unwrap_or_default()
}

/// Ruta de un URI `file://` de OSC 7, solo si el host es esta máquina: vacío, `localhost` o `host`,
/// sin distinguir mayúsculas y con o sin dominio (se compara lo que va antes del primer «.»). Así el
/// prompt honesto de otra máquina (un servidor por ssh) no mueve la carpeta del panel; un OSC 7 con
/// host vacío sigue contando, venga de donde venga (un `cat` de un archivo que lo traiga). El host no
/// se decodifica, así que uno con `%XX` no coincide. Luego se decodifican los `%XX` de la ruta. Si no
/// es `file://`, si el host es otro, si un `%` está mal formado, si queda un NUL o si el resultado
/// no es UTF-8, `None`.
fn decode_file_uri_on(uri: &[u8], host: &str) -> Option<PathBuf> {
    fn hex(b: u8) -> Option<u8> {
        (b as char).to_digit(16).map(|d| d as u8)
    }
    fn label(h: &[u8]) -> &[u8] {
        h.split(|&b| b == b'.').next().unwrap_or_default()
    }

    let rest = uri.strip_prefix(b"file://")?;
    let slash = rest.iter().position(|&b| b == b'/')?;
    let (uri_host, path) = rest.split_at(slash);
    let mine = label(host.as_bytes());
    let local = uri_host.is_empty()
        || uri_host.eq_ignore_ascii_case(b"localhost")
        || (!mine.is_empty() && label(uri_host).eq_ignore_ascii_case(mine));
    if !local {
        return None;
    }
    let mut out = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        if path[i] == b'%' {
            let (hi, lo) = (hex(*path.get(i + 1)?)?, hex(*path.get(i + 2)?)?);
            out.push(hi << 4 | lo);
            i += 3;
        } else {
            out.push(path[i]);
            i += 1;
        }
    }
    if out.contains(&0) {
        return None;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::HUESO;
    use crate::vt::{GridSize, Vt};

    fn vt() -> Vt {
        let size = GridSize {
            cols: 80,
            rows: 24,
            cell_w: 9,
            cell_h: 18,
        };
        Vt::new(size, &HUESO).unwrap()
    }

    #[test]
    fn answers_device_attributes() {
        let mut vt = vt();
        vt.write(b"\x1b[c");
        assert!(vt.take_pty_output().starts_with(b"\x1b[?62"));
    }

    #[test]
    fn answers_cursor_position() {
        let mut vt = vt();
        vt.write(b"ab\x1b[6n");
        assert_eq!(vt.take_pty_output(), b"\x1b[1;3R");
    }

    #[test]
    fn reports_size_in_pixels() {
        let mut vt = vt();
        vt.write(b"\x1b[14t");
        assert_eq!(vt.take_pty_output(), b"\x1b[4;432;720t");
    }

    #[test]
    fn title_event() {
        let mut vt = vt();
        vt.write(b"\x1b]2;nvim\x07");
        assert_eq!(vt.take_events(), vec![Event::Title("nvim".into())]);
    }

    fn osc2(title: &str) -> Vec<u8> {
        [b"\x1b]2;", title.as_bytes(), b"\x07"].concat()
    }

    #[test]
    fn title_is_capped() {
        let mut vt = vt();
        // Se cuentan caracteres, no bytes: 1000 «ñ» son 2000 bytes y caben en el búfer de OSC.
        vt.write(&osc2(&"ñ".repeat(1000)));
        assert_eq!(vt.take_events(), vec![Event::Title("ñ".repeat(256))]);
        vt.write(&osc2(&"a".repeat(1000)));
        assert_eq!(vt.take_events(), vec![Event::Title("a".repeat(256))]);
        // Más de 2048 bytes ni llega: libghostty descarta el OSC entero (osc.zig:361 y 799).
        vt.write(&osc2(&"a".repeat(10_000)));
        assert_eq!(vt.take_events(), vec![]);
    }

    #[test]
    fn texts_lose_controls_and_invisibles() {
        // ESC, BEL, DEL and the C1 CSI (U+009B) are dropped.
        assert_eq!(cap_text(b"a\x1b[31mb\x07c\x7fd\xc2\x9be"), "a[31mbcde");
        assert_eq!(cap_text("uno\ndos\ttres\r".as_bytes()), "uno dos tres ");
        assert_eq!(
            cap_text("abc\u{202E}def\u{200B}g\u{2066}h\u{FEFF}".as_bytes()),
            "abcdefgh"
        );
        assert_eq!(cap_text("ñandú 🦀 漢字".as_bytes()), "ñandú 🦀 漢字");

        let mut vt = vt();
        vt.write(&osc2("ab\u{202E}cd"));
        assert_eq!(vt.take_events(), vec![Event::Title("abcd".into())]);

        // The cap counts what is left, not what was removed.
        let long = format!("{}\u{200B}{}", "a".repeat(150), "a".repeat(150));
        assert_eq!(cap_text(long.as_bytes()), "a".repeat(256));
        // Removed characters do not eat the budget either when they come first (3 bytes each).
        for n in [300, 400] {
            let hidden = format!("{}hola", "\u{200B}".repeat(n));
            assert_eq!(cap_text(hidden.as_bytes()), "hola", "{n}");
        }
        // A long legit title still stops at 256 characters.
        assert_eq!(cap_text("漢".repeat(600).as_bytes()), "漢".repeat(256));
        // Line and paragraph separators break words like `\n`: they become a space.
        assert_eq!(cap_text("uno\u{2028}dos".as_bytes()), "uno dos");
        assert_eq!(cap_text("uno\u{2029}dos".as_bytes()), "uno dos");
    }

    #[test]
    fn texts_keep_compound_emoji() {
        // ZWJ and ZWNJ join or split letters and emoji, they do not reorder: they stay.
        assert_eq!(cap_text("👩\u{200D}💻".as_bytes()), "👩\u{200D}💻");
        assert_eq!(cap_text("a\u{200C}b".as_bytes()), "a\u{200C}b");
        // The other zero-width and direction marks are still dropped.
        assert_eq!(cap_text("a\u{200B}b\u{200E}c\u{200F}d".as_bytes()), "abcd");
    }

    #[test]
    fn a_joiner_only_counts_after_something_visible() {
        // With nothing visible before, a ZWJ or ZWNJ is dropped and does not eat the cap.
        assert_eq!(
            cap_text(format!("{}x", "\u{200D}".repeat(300)).as_bytes()),
            "x"
        );
        assert_eq!(cap_text("\u{200D}".as_bytes()), "");
        assert_eq!(cap_text("\u{200C}x".as_bytes()), "x");
        assert_eq!(cap_text("a \u{200D}b".as_bytes()), "a b");
        assert_eq!(cap_text("a\n\u{200D}b".as_bytes()), "a b");
        // A run of them after something visible collapses to one.
        assert_eq!(
            cap_text("a\u{200D}\u{200D}\u{200D}b".as_bytes()),
            "a\u{200D}b"
        );
        assert_eq!(cap_text("a\u{200D}\u{200C}b".as_bytes()), "a\u{200D}b");
    }

    #[test]
    fn pwd_decodes_percent_and_host() {
        assert_eq!(
            decode_file_uri(b"file://localhost/Users/j/mi%20repo"),
            Some("/Users/j/mi repo".into())
        );
        assert_eq!(decode_file_uri(b"file://otra-maquina/tmp"), None);
        assert_eq!(decode_file_uri(b"file:///tmp"), Some("/tmp".into()));
        assert_eq!(decode_file_uri(b"file:///a%FF"), None); // no es UTF-8
        assert_eq!(decode_file_uri(b"http://x/y"), None);
        assert_eq!(decode_file_uri(b"file:///a%00b"), None); // NUL
        assert_eq!(decode_file_uri(b"file:///a%2"), None); // % incompleto
    }

    #[test]
    fn osc7_only_from_this_machine() {
        let host = "mac-de-ana.local";
        for ok in [
            &b"file:///tmp"[..],
            b"file://localhost/tmp",
            b"file://LOCALHOST/tmp",
            b"file://mac-de-ana.local/tmp",
            b"file://MAC-DE-ANA/tmp",
            b"file://mac-de-ana/tmp",
        ] {
            assert_eq!(
                decode_file_uri_on(ok, host),
                Some("/tmp".into()),
                "{}",
                String::from_utf8_lossy(ok)
            );
        }
        for foreign in [
            &b"file://otra/tmp"[..],
            b"file://servidor.empresa.com/tmp",
            b"file://mac-de-ana-2/tmp",
            b"file://.local/tmp",
            b"file://mac-de-ana%2Elocal/tmp",
        ] {
            assert_eq!(
                decode_file_uri_on(foreign, host),
                None,
                "{}",
                String::from_utf8_lossy(foreign)
            );
        }
        // Without a machine name (gethostname failed) only empty and localhost count.
        assert_eq!(decode_file_uri_on(b"file:///tmp", ""), Some("/tmp".into()));
        assert_eq!(
            decode_file_uri_on(b"file://localhost/tmp", ""),
            Some("/tmp".into())
        );
        assert_eq!(decode_file_uri_on(b"file://.x/tmp", ""), None);
        assert_eq!(decode_file_uri_on(b"file://otra/tmp", ""), None);
    }

    #[test]
    fn osc7_uses_this_machine_name() {
        let local = format!("file://{}/tmp", this_host());
        assert!(!this_host().is_empty());
        assert_eq!(decode_file_uri(local.as_bytes()), Some("/tmp".into()));
    }

    #[test]
    fn events_keep_sequence_order() {
        let mut vt = vt();
        vt.write(b"\x1b]2;a\x07\x07\x1b]2;b\x07\x1b]7;file:///tmp\x07\x1b]52;c;aG9sYQ==\x07\x07");
        assert_eq!(
            vt.take_events(),
            vec![
                Event::Title("a".into()),
                Event::Bell,
                Event::Title("b".into()),
                Event::Pwd("/tmp".into()),
                Event::Clipboard("hola".into()),
                Event::Bell,
            ]
        );
    }

    #[test]
    fn consecutive_bells_are_one_event() {
        let mut vt = vt();
        vt.write(b"\x07\x07\x07\x1b]2;a\x07\x07\x07");
        assert_eq!(
            vt.take_events(),
            vec![Event::Bell, Event::Title("a".into()), Event::Bell]
        );
    }

    #[test]
    fn events_per_batch_are_capped() {
        let mut vt = vt();
        // OSC 52: no dice cómo quedó el panel, así que pasado el tope no se rescata.
        vt.write(&b"\x1b]52;c;aG9sYQ==\x07".repeat(EVENTS_CAP + 10));
        assert_eq!(vt.take_events().len(), EVENTS_CAP);
    }

    fn status(id: &str, state: RunState) -> Event {
        Event::ProgramStatus {
            id: id.into(),
            app: String::new(),
            state,
            kind: BlockedKind::None,
            progress: None,
            title: String::new(),
            message: String::new(),
        }
    }

    fn clear(id: &str) -> Event {
        Event::ProgramStatusClear { id: id.into() }
    }

    #[test]
    fn past_the_cap_the_last_state_survives() {
        let mut vt = vt();
        vt.write(&b"\x1b]9;x\x07".repeat(EVENTS_CAP));
        vt.write(
            b"\x1b]2;a\x07\x1b]2;b\x07\x1b]7;file:///tmp\x07\
              \x1b]7501;state=working:id=x\x07\x1b]7501;state=blocked:id=x\x07\
              \x1b]7501;state=working:id=y\x07\x1b]7501;state=clear:id=y\x07\
              \x1b]133;D;0\x07\x07\x1b]9;tarde\x07",
        );
        let events = vt.take_events();
        assert_eq!(
            events[EVENTS_CAP..],
            [
                Event::Title("b".into()),
                Event::Pwd("/tmp".into()),
                status("x", RunState::Blocked),
                clear("y"),
                Event::CommandEnd { exit: Some(0) },
                Event::Notify {
                    title: String::new(),
                    body: "tarde".into()
                },
            ]
        );
    }

    #[test]
    fn a_clear_takes_its_children_with_it() {
        let mut rescued = Vec::new();
        for event in [
            status("a", RunState::Working),
            status("a/b", RunState::Working),
            status("ab", RunState::Working),
            clear("x/y"),
            Event::Title("t".into()),
            clear("a"),
        ] {
            keep_last(&mut rescued, event);
        }
        // «ab» no cuelga de «a»: solo `a/…`.
        let title = Event::Title("t".into());
        let ab = status("ab", RunState::Working);
        assert_eq!(
            rescued,
            [ab.clone(), clear("x/y"), title.clone(), clear("a")]
        );
        keep_last(&mut rescued, clear("x"));
        assert_eq!(rescued, [ab, title.clone(), clear("a"), clear("x")]);
        keep_last(&mut rescued, clear(""));
        assert_eq!(rescued, [title, clear("")]);
    }

    #[test]
    fn a_status_keeps_the_clear_before_it() {
        // El borrado de antes sigue valiendo para los hijos (o para todos): el estado nuevo no lo quita.
        for id in ["", "a"] {
            let mut rescued = Vec::new();
            keep_last(&mut rescued, clear(id));
            keep_last(&mut rescued, status(id, RunState::Working));
            assert_eq!(rescued, [clear(id), status(id, RunState::Working)]);
        }
    }

    #[test]
    fn past_the_cap_the_last_notice_survives() {
        // Codex sin rollout avisa que terminó con OSC 9 (`tsuba-agentes`, estado.rs).
        let mut vt = vt();
        vt.write(&b"\x1b]2;t\x07".repeat(EVENTS_CAP));
        vt.write(b"\x1b]9;uno\x07\x1b]9;listo\x07");
        let events = vt.take_events();
        assert_eq!(
            events[EVENTS_CAP..],
            [Event::Notify {
                title: String::new(),
                body: "listo".into()
            }]
        );
    }

    #[test]
    fn rescued_state_is_bounded() {
        let mut rescued = Vec::new();
        for i in 0..200 {
            keep_last(&mut rescued, status(&i.to_string(), RunState::Working));
        }
        assert_eq!(rescued.len(), RESCUED_MAX);
        assert_eq!(rescued.last(), Some(&status("199", RunState::Working)));
        assert_eq!(rescued.first(), Some(&status("136", RunState::Working)));
    }

    #[test]
    fn osc52_becomes_clipboard_event() {
        let mut vt = vt();
        vt.write(b"\x1b]52;c;aG9sYQ==\x07");
        assert_eq!(vt.take_events(), vec![Event::Clipboard("hola".into())]);
    }

    #[test]
    fn sync_output_holds_render() {
        let mut vt = vt();
        vt.write(b"\x1b[?2026h");
        assert!(vt.render_held());
        vt.write(b"\x1b[?2026l");
        assert!(!vt.render_held());
    }

    #[test]
    fn release_render_hold_clears_mode() {
        let mut vt = vt();
        vt.write(b"\x1b[?2026h");
        vt.release_render_hold();
        assert!(!vt.render_held());
        // DECRQM: el modo quedó apagado de verdad (2 = reset).
        vt.write(b"\x1b[?2026$p");
        assert_eq!(vt.take_pty_output(), b"\x1b[?2026;2$y");
    }

    #[test]
    fn resize_updates_size_report() {
        let mut vt = vt();
        vt.resize(GridSize {
            cols: 100,
            rows: 30,
            cell_w: 10,
            cell_h: 20,
        })
        .unwrap();
        vt.write(b"\x1b[14t");
        assert_eq!(vt.take_pty_output(), b"\x1b[4;600;1000t");
    }

    #[test]
    fn pwd_event() {
        let mut vt = vt();
        vt.write(b"\x1b]7;file://localhost/Users/j/mi%20repo\x07");
        assert_eq!(
            vt.take_events(),
            vec![Event::Pwd("/Users/j/mi repo".into())]
        );
        vt.write(b"\x1b]7;\x07");
        assert_eq!(vt.take_events(), vec![]);
        // An honest prompt from another machine (over ssh) names its host: the pane's folder does not move.
        vt.write(b"\x1b]7;file://servidor.empresa.com/etc\x07");
        assert_eq!(vt.take_events(), vec![]);
    }

    // OSC 7501 como lo manda un programa: pares `clave=valor` separados por `:`; `title` y `msg` van en base64
    // (program_status.zig:1-37).
    #[test]
    fn osc_7501_reports_state() {
        let mut vt = vt();
        vt.write(
            b"\x1b]7501;state=working:app=claude-code:progress=40:title=Q2xhdWRlIENvZGU=\x1b\\",
        );
        // «Allow Bash?» en base64.
        vt.write(
            b"\x1b]7501;state=blocked:kind=permission:app=claude-code:msg=QWxsb3cgQmFzaD8=\x07",
        );
        vt.write(b"\x1b]7501;state=done:id=build/test:app=cargo\x07");
        assert_eq!(
            vt.take_events(),
            vec![
                Event::ProgramStatus {
                    id: String::new(),
                    app: "claude-code".into(),
                    state: RunState::Working,
                    kind: BlockedKind::None,
                    progress: Some(40),
                    title: "Claude Code".into(),
                    message: String::new(),
                },
                Event::ProgramStatus {
                    id: String::new(),
                    app: "claude-code".into(),
                    state: RunState::Blocked,
                    kind: BlockedKind::Permission,
                    progress: None,
                    title: String::new(),
                    message: "Allow Bash?".into(),
                },
                Event::ProgramStatus {
                    id: "build/test".into(),
                    app: "cargo".into(),
                    state: RunState::Done,
                    kind: BlockedKind::None,
                    progress: None,
                    title: String::new(),
                    message: String::new(),
                },
            ]
        );
    }

    #[test]
    fn osc_7501_clear_removes_records() {
        let mut vt = vt();
        vt.write(b"\x1b]7501;state=clear\x07\x1b]7501;state=clear:id=build\x07");
        assert_eq!(
            vt.take_events(),
            vec![
                Event::ProgramStatusClear { id: String::new() },
                Event::ProgramStatusClear { id: "build".into() },
            ]
        );
    }

    #[test]
    fn osc_7501_probe_is_answered() {
        let mut vt = vt();
        vt.write(b"\x1b]7501;?\x07");
        // Lo arma libghostty (stream_terminal.zig): `?` y los estados y tipos que acepta.
        assert!(vt.take_pty_output().starts_with(b"\x1b]7501;?"));
        assert_eq!(vt.take_events(), vec![]);
    }

    #[test]
    fn notifications_from_9_and_777() {
        let mut vt = vt();
        vt.write(b"\x1b]9;hola\x07\x1b]777;notify;T;B\x07");
        assert_eq!(
            vt.take_events(),
            vec![
                Event::Notify {
                    title: String::new(),
                    body: "hola".into(),
                },
                Event::Notify {
                    title: "T".into(),
                    body: "B".into(),
                },
            ]
        );
    }

    #[test]
    fn command_end_carries_the_exit() {
        let mut vt = vt();
        // El inicio del prompt y de la salida no avisan nada: solo el fin del comando.
        vt.write(b"\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;2\x07");
        assert_eq!(vt.take_events(), vec![Event::CommandEnd { exit: Some(2) }]);
        vt.write(b"\x1b]133;A\x07\x1b]133;C\x07\x1b]133;D\x07");
        assert_eq!(vt.take_events(), vec![Event::CommandEnd { exit: None }]);
    }

    #[test]
    fn long_texts_are_cut() {
        let mut vt = vt();
        // Como el título: se cuentan caracteres, y 1000 «ñ» (2000 bytes) caben en el búfer de OSC.
        vt.write(&[b"\x1b]9;", "ñ".repeat(1000).as_bytes(), b"\x07"].concat());
        assert_eq!(
            vt.take_events(),
            vec![Event::Notify {
                title: String::new(),
                body: "ñ".repeat(256),
            }]
        );
        // Un `msg` de 7501 puede traer hasta 2048 bytes (program_status.zig:71).
        let msg = "a".repeat(1000);
        let b64 = base64(msg.as_bytes());
        vt.write(&[b"\x1b]7501;state=error:msg=", b64.as_bytes(), b"\x07"].concat());
        let events = vt.take_events();
        let [Event::ProgramStatus { message, .. }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(message, &"a".repeat(256));
        // Un body de 10 000 caracteres ni llega: libghostty descarta el OSC entero (osc.zig:361).
        vt.write(&[b"\x1b]9;", "a".repeat(10_000).as_bytes(), b"\x07"].concat());
        assert_eq!(vt.take_events(), vec![]);
    }

    /// Base64 estándar con relleno, solo para armar las pruebas.
    fn base64(raw: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in raw.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn clipboard_and_title_are_never_read_back() {
        let mut vt = vt();
        vt.write(b"\x1b]2;secreto\x07");
        vt.write(b"\x1b]52;c;?\x07\x1b[21t");
        assert_eq!(vt.take_pty_output(), b"");
    }
}
