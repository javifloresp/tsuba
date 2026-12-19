//! Declaraciones a mano de
//! `include/ghostty/vt/{types,color,device,size_report,modes,terminal,render,style,sgr,screen}.h`
//! del commit fijado en `scripts/vt.sh`. Solo lo que se usa: cada tarea agrega lo suyo.

use std::ffi::{c_int, c_void};

pub type GhosttyResult = c_int;
pub const GHOSTTY_SUCCESS: GhosttyResult = 0;

pub type GhosttyTerminal = *mut c_void;

/// Cadena prestada (types.h).
#[repr(C)]
pub struct GhosttyString {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GhosttyColorRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

// GhosttyTerminalOption
pub const GHOSTTY_TERMINAL_OPT_USERDATA: c_int = 0;
pub const GHOSTTY_TERMINAL_OPT_WRITE_PTY: c_int = 1;
pub const GHOSTTY_TERMINAL_OPT_BELL: c_int = 2;
pub const GHOSTTY_TERMINAL_OPT_XTVERSION: c_int = 4;
pub const GHOSTTY_TERMINAL_OPT_TITLE_CHANGED: c_int = 5;
pub const GHOSTTY_TERMINAL_OPT_SIZE: c_int = 6;
pub const GHOSTTY_TERMINAL_OPT_DEVICE_ATTRIBUTES: c_int = 8;
pub const GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND: c_int = 11;
pub const GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND: c_int = 12;
pub const GHOSTTY_TERMINAL_OPT_COLOR_CURSOR: c_int = 13;
/// Recibe un puntero a `GhosttyColorRgb[256]`.
pub const GHOSTTY_TERMINAL_OPT_COLOR_PALETTE: c_int = 14;
pub const GHOSTTY_TERMINAL_OPT_PWD_CHANGED: c_int = 25;
pub const GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE: c_int = 26;
/// Recibe un puntero a `GhosttyTerminalModeConfig`; cambia el valor actual y el que restaura RIS.
pub const GHOSTTY_TERMINAL_OPT_MODE_DEFAULT: c_int = 33;
/// Recibe un puntero a `GhosttyTerminalModeConfig`.
pub const GHOSTTY_TERMINAL_OPT_MODE: c_int = 34;
pub const GHOSTTY_TERMINAL_OPT_RENDER_HOLD: c_int = 41;
pub const GHOSTTY_TERMINAL_OPT_DESKTOP_NOTIFICATION: c_int = 29;
pub const GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT: c_int = 42;
pub const GHOSTTY_TERMINAL_OPT_PROGRAM_STATUS: c_int = 46;

// GhosttyTerminalData
pub const GHOSTTY_TERMINAL_DATA_TITLE: c_int = 12;
pub const GHOSTTY_TERMINAL_DATA_PWD: c_int = 13;

/// `GhosttyMode` (modes.h): DEC privado `n`, ANSI `n | 0x8000`.
pub type GhosttyMode = u16;
pub const GHOSTTY_MODE_SYNC_OUTPUT: GhosttyMode = 2026;
pub const GHOSTTY_MODE_GRAPHEME_CLUSTER: GhosttyMode = 2027;

#[repr(C)]
pub struct GhosttyTerminalModeConfig {
    pub mode: GhosttyMode,
    pub value: bool,
}

// device.h
pub const GHOSTTY_DA_CONFORMANCE_LEVEL_2: u16 = 62;
pub const GHOSTTY_DA_FEATURE_ANSI_COLOR: u16 = 22;
pub const GHOSTTY_DA_DEVICE_TYPE_VT220: u16 = 1;

#[repr(C)]
pub struct GhosttyDeviceAttributesPrimary {
    pub conformance_level: u16,
    pub features: [u16; 64],
    pub num_features: usize,
}

#[repr(C)]
pub struct GhosttyDeviceAttributesSecondary {
    pub device_type: u16,
    pub firmware_version: u16,
    pub rom_cartridge: u16,
}

#[repr(C)]
pub struct GhosttyDeviceAttributesTertiary {
    pub unit_id: u32,
}

#[repr(C)]
pub struct GhosttyDeviceAttributes {
    pub primary: GhosttyDeviceAttributesPrimary,
    pub secondary: GhosttyDeviceAttributesSecondary,
    pub tertiary: GhosttyDeviceAttributesTertiary,
}

// size_report.h
#[repr(C)]
pub struct GhosttySizeReportSize {
    pub rows: u16,
    pub columns: u16,
    pub cell_width: u32,
    pub cell_height: u32,
}

// Portapapeles (terminal.h:683-881)
pub const GHOSTTY_CLIPBOARD_LOCATION_STANDARD: c_int = 0;
pub const GHOSTTY_CLIPBOARD_WRITE_RESULT_SUCCESS: c_int = 0;
pub const GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED: c_int = 2;
pub const GHOSTTY_CLIPBOARD_WRITE_RESULT_INVALID_DATA: c_int = 4;

#[repr(C)]
pub struct GhosttyClipboardContent {
    pub mime: GhosttyString,
    pub data: GhosttyString,
}

#[repr(C)]
pub struct GhosttyClipboardWriteReply {
    pub size: usize,
    pub result: c_int,
    pub remember: bool,
}

pub type GhosttyClipboardWriteReplyFn = unsafe extern "C" fn(
    write: *const GhosttyClipboardWrite,
    reply: *const GhosttyClipboardWriteReply,
);

/// Solo se leen los campos que usamos; el resto está para que la disposición coincida.
#[repr(C)]
pub struct GhosttyClipboardWrite {
    pub size: usize,
    pub location: c_int,
    pub contents: *const GhosttyClipboardContent,
    pub contents_len: usize,
    pub _name: GhosttyString,
    pub _granted: bool,
    pub _can_remember: bool,
    pub _ctx: *const c_void,
    pub reply: Option<GhosttyClipboardWriteReplyFn>,
}

/// OSC 9 y OSC 777 (terminal.h:1077-1111). El título viene vacío si el protocolo no lo trae.
#[repr(C)]
pub struct GhosttyTerminalDesktopNotification {
    pub size: usize,
    pub title: GhosttyString,
    pub body: GhosttyString,
}

// GhosttyProgramStatusState (terminal.h:1172-1202)
pub const GHOSTTY_PROGRAM_STATUS_STATE_IDLE: c_int = 0;
pub const GHOSTTY_PROGRAM_STATUS_STATE_WORKING: c_int = 1;
pub const GHOSTTY_PROGRAM_STATUS_STATE_DONE: c_int = 2;
pub const GHOSTTY_PROGRAM_STATUS_STATE_BLOCKED: c_int = 3;
pub const GHOSTTY_PROGRAM_STATUS_STATE_ERROR: c_int = 4;
pub const GHOSTTY_PROGRAM_STATUS_STATE_CLEAR: c_int = 5;

// GhosttyProgramStatusKind (terminal.h:1204-1224)
pub const GHOSTTY_PROGRAM_STATUS_KIND_PERMISSION: c_int = 1;
pub const GHOSTTY_PROGRAM_STATUS_KIND_QUESTION: c_int = 2;
pub const GHOSTTY_PROGRAM_STATUS_KIND_AUTH: c_int = 3;

/// OSC 7501 (terminal.h:1226-1395). `progress` es -1 cuando no hay porcentaje.
#[repr(C)]
pub struct GhosttyTerminalProgramStatus {
    pub size: usize,
    pub state: c_int,
    pub kind: c_int,
    pub progress: i8,
    pub id: GhosttyString,
    pub app: GhosttyString,
    pub title: GhosttyString,
    pub message: GhosttyString,
}

// GhosttySemanticPromptKind (terminal.h:1397-1423)
pub const GHOSTTY_SEMANTIC_PROMPT_COMMAND_END: c_int = 4;

/// OSC 133 (terminal.h:1455-1513).
#[repr(C)]
pub struct GhosttyTerminalSemanticPrompt {
    pub size: usize,
    pub kind: c_int,
    pub prompt_kind: c_int,
    pub has_exit_code: bool,
    pub exit_code: i32,
    pub command: GhosttyString,
    pub error: GhosttyString,
}

unsafe extern "C" {
    pub fn ghostty_terminal_new(
        allocator: *const c_void,
        terminal: *mut GhosttyTerminal,
        cols: u16,
        rows: u16,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_free(terminal: GhosttyTerminal);
    pub fn ghostty_terminal_resize(
        terminal: GhosttyTerminal,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_set(
        terminal: GhosttyTerminal,
        option: c_int,
        value: *const c_void,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_get(
        terminal: GhosttyTerminal,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_vt_write(terminal: GhosttyTerminal, data: *const u8, len: usize);
}

// render.h, style.h, sgr.h y screen.h: filas, celdas y cursor para dibujar.
pub const GHOSTTY_INVALID_VALUE: GhosttyResult = -2;
pub const GHOSTTY_OUT_OF_SPACE: GhosttyResult = -3;

pub type GhosttyRenderState = *mut c_void;
pub type GhosttyRenderStateRowIterator = *mut c_void;
pub type GhosttyRenderStateRowCells = *mut c_void;
pub type GhosttyCell = u64;

/// Búfer del que llama (types.h). Con OUT_OF_SPACE, `len` trae lo que hace falta.
#[repr(C)]
pub struct GhosttyBuffer {
    pub ptr: *mut u8,
    pub cap: usize,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union GhosttyStyleColorValue {
    pub palette: u8,
    pub rgb: GhosttyColorRgb,
    pub _padding: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyStyleColor {
    pub tag: c_int,
    pub value: GhosttyStyleColorValue,
}

/// Con tamaño. Los colores no se leen: FG_COLOR y BG_COLOR de la celda ya los resuelven.
#[repr(C)]
pub struct GhosttyStyle {
    pub size: usize,
    pub _fg_color: GhosttyStyleColor,
    pub _bg_color: GhosttyStyleColor,
    pub _underline_color: GhosttyStyleColor,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub _blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub _overline: bool,
    pub underline: c_int,
}

// GhosttySgrUnderline (sgr.h)
pub const GHOSTTY_SGR_UNDERLINE_NONE: c_int = 0;
pub const GHOSTTY_SGR_UNDERLINE_DOUBLE: c_int = 2;

/// Con tamaño (render.h:549). Si `viewport_has_value` es falso, x, y y `wide_tail` no valen.
#[repr(C)]
pub struct GhosttyRenderStateCursor {
    pub size: usize,
    pub viewport_has_value: bool,
    pub viewport_x: u16,
    pub viewport_y: u16,
    pub wide_tail: bool,
    pub visible: bool,
    pub blinking: bool,
    pub _password_input: bool,
    pub visual_style: c_int,
}

// GhosttyRenderStateCursorVisualStyle
pub const GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_BAR: c_int = 0;
pub const GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_UNDERLINE: c_int = 2;
pub const GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_BLOCK_HOLLOW: c_int = 3;

/// terminal.h:405-417.
#[repr(C)]
#[derive(Default)]
pub struct GhosttyTerminalScrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

pub const GHOSTTY_TERMINAL_DATA_SCROLLBAR: c_int = 9;

// GhosttyRenderStateData
pub const GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR: c_int = 4;
pub const GHOSTTY_RENDER_STATE_DATA_COLOR_BACKGROUND: c_int = 5;
pub const GHOSTTY_RENDER_STATE_DATA_COLOR_FOREGROUND: c_int = 6;
pub const GHOSTTY_RENDER_STATE_DATA_CURSOR: c_int = 18;
// GhosttyRenderStateRowData
pub const GHOSTTY_RENDER_STATE_ROW_DATA_CELLS: c_int = 3;
/// `GhosttyRenderStateRowSelection`; NO_VALUE si la fila no toca la selección (render.h:443-508).
pub const GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION: c_int = 4;

/// Con tamaño. Columnas inclusivas.
#[repr(C)]
pub struct GhosttyRenderStateRowSelection {
    pub size: usize,
    pub start_x: u16,
    pub end_x: u16,
}
// GhosttyRenderStateRowCellsData
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW: c_int = 1;
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE: c_int = 2;
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR: c_int = 5;
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR: c_int = 6;
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING: c_int = 8;
pub const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8: c_int = 9;
// GhosttyCellData / GhosttyCellWide (screen.h)
pub const GHOSTTY_CELL_DATA_WIDE: c_int = 3;
pub const GHOSTTY_CELL_WIDE_NARROW: c_int = 0;
pub const GHOSTTY_CELL_WIDE_WIDE: c_int = 1;
pub const GHOSTTY_CELL_WIDE_SPACER_TAIL: c_int = 2;
pub const GHOSTTY_CELL_WIDE_SPACER_HEAD: c_int = 3;

unsafe extern "C" {
    pub fn ghostty_render_state_new(
        allocator: *const c_void,
        state: *mut GhosttyRenderState,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_free(state: GhosttyRenderState);
    pub fn ghostty_render_state_update(
        state: GhosttyRenderState,
        terminal: GhosttyTerminal,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_get(
        state: GhosttyRenderState,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_clean(state: GhosttyRenderState) -> GhosttyResult;

    pub fn ghostty_render_state_row_iterator_new(
        allocator: *const c_void,
        out_iterator: *mut GhosttyRenderStateRowIterator,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_row_iterator_free(iterator: GhosttyRenderStateRowIterator);
    #[cfg(test)]
    pub fn ghostty_render_state_row_iterator_next(iterator: GhosttyRenderStateRowIterator) -> bool;
    pub fn ghostty_render_state_row_iterator_next_dirty(
        iterator: GhosttyRenderStateRowIterator,
        out_y: *mut u16,
    ) -> bool;
    pub fn ghostty_render_state_row_get(
        iterator: GhosttyRenderStateRowIterator,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;

    pub fn ghostty_render_state_row_cells_new(
        allocator: *const c_void,
        out_cells: *mut GhosttyRenderStateRowCells,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_row_cells_next(cells: GhosttyRenderStateRowCells) -> bool;
    pub fn ghostty_render_state_row_cells_get(
        cells: GhosttyRenderStateRowCells,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_render_state_row_cells_free(cells: GhosttyRenderStateRowCells);

    pub fn ghostty_cell_get(cell: GhosttyCell, data: c_int, out: *mut c_void) -> GhosttyResult;
}

// Teclado (key/event.h y key/encoder.h).
pub type GhosttyKeyEncoder = *mut c_void;
pub type GhosttyKeyEvent = *mut c_void;
/// `GhosttyKeyEncoderOption` y `GhosttyOptionAsAlt` (key/encoder.h:69-107).
pub const GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT: c_int = 6;
pub const GHOSTTY_OPTION_AS_ALT_FALSE: c_int = 0;

unsafe extern "C" {
    pub fn ghostty_key_encoder_new(
        allocator: *const c_void,
        encoder: *mut GhosttyKeyEncoder,
    ) -> GhosttyResult;
    pub fn ghostty_key_encoder_free(encoder: GhosttyKeyEncoder);
    pub fn ghostty_key_encoder_setopt(
        encoder: GhosttyKeyEncoder,
        option: c_int,
        value: *const c_void,
    );
    pub fn ghostty_key_encoder_setopt_from_terminal(
        encoder: GhosttyKeyEncoder,
        terminal: GhosttyTerminal,
    );
    pub fn ghostty_key_encoder_encode(
        encoder: GhosttyKeyEncoder,
        event: GhosttyKeyEvent,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_key_event_new(
        allocator: *const c_void,
        event: *mut GhosttyKeyEvent,
    ) -> GhosttyResult;
    pub fn ghostty_key_event_free(event: GhosttyKeyEvent);
    pub fn ghostty_key_event_set_action(event: GhosttyKeyEvent, action: c_int);
    pub fn ghostty_key_event_set_key(event: GhosttyKeyEvent, key: c_int);
    pub fn ghostty_key_event_set_consumed_mods(event: GhosttyKeyEvent, consumed_mods: u16);
    pub fn ghostty_key_event_set_mods(event: GhosttyKeyEvent, mods: u16);
    /// No copia: `utf8` tiene que vivir hasta el `encode`.
    pub fn ghostty_key_event_set_utf8(event: GhosttyKeyEvent, utf8: *const u8, len: usize);
    pub fn ghostty_key_event_set_unshifted_codepoint(event: GhosttyKeyEvent, codepoint: u32);
}

// Pegado (paste.h, io.h).
pub const GHOSTTY_REJECTED: GhosttyResult = -7;
pub const GHOSTTY_PASTE_SOURCE_TEXT: c_int = 1;

pub type GhosttyWriterFn =
    unsafe extern "C" fn(userdata: *mut c_void, data: *const u8, len: usize) -> bool;

#[repr(C)]
pub struct GhosttyWriter {
    pub write: Option<GhosttyWriterFn>,
    pub userdata: *mut c_void,
}

pub type GhosttyMimeReaderFn =
    unsafe extern "C" fn(userdata: *mut c_void, mime: GhosttyString, writer: GhosttyWriter) -> bool;

#[repr(C)]
pub struct GhosttyMimeReader {
    pub read: Option<GhosttyMimeReaderFn>,
    pub userdata: *mut c_void,
}

/// Con tamaño (paste.h).
#[repr(C)]
pub struct GhosttyPaste {
    pub size: usize,
    pub location: c_int,
    pub source: c_int,
    pub mimes: *const GhosttyString,
    pub mimes_len: usize,
    pub reader: GhosttyMimeReader,
    pub allow_unsafe: bool,
}

// Foco (focus.h) y modos.
pub const GHOSTTY_FOCUS_GAINED: c_int = 0;
pub const GHOSTTY_FOCUS_LOST: c_int = 1;
pub const GHOSTTY_MODE_FOCUS_EVENT: GhosttyMode = 1004;
/// Entrada y salida: `GhosttyTerminalModeConfig` con `mode` puesto.
pub const GHOSTTY_TERMINAL_DATA_MODE: c_int = 37;

// Vista (terminal.h:290-363 y 2848).
pub const GHOSTTY_TERMINAL_DATA_VIEWPORT_ACTIVE: c_int = 32;
pub const GHOSTTY_SCROLL_VIEWPORT_BOTTOM: c_int = 1;

/// La unión del valor mide 16 bytes con alineación de 8 (`uint64_t _padding[2]`).
#[repr(C)]
pub struct GhosttyTerminalScrollViewport {
    pub tag: c_int,
    pub value: [u64; 2],
}

unsafe extern "C" {
    pub fn ghostty_terminal_paste(
        terminal: GhosttyTerminal,
        paste: *const GhosttyPaste,
        out_written: *mut bool,
    ) -> GhosttyResult;
    pub fn ghostty_focus_encode(
        event: c_int,
        buf: *mut u8,
        cap: usize,
        out_written: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_scroll_viewport(
        terminal: GhosttyTerminal,
        behavior: GhosttyTerminalScrollViewport,
    );
}

// Ratón (mouse/event.h, mouse/encoder.h).
pub type GhosttyMouseEncoder = *mut c_void;
pub type GhosttyMouseEvent = *mut c_void;
pub const GHOSTTY_MOUSE_ACTION_PRESS: c_int = 0;
pub const GHOSTTY_MOUSE_ACTION_RELEASE: c_int = 1;
pub const GHOSTTY_MOUSE_ACTION_MOTION: c_int = 2;
pub const GHOSTTY_MOUSE_BUTTON_LEFT: c_int = 1;
pub const GHOSTTY_MOUSE_BUTTON_RIGHT: c_int = 2;
pub const GHOSTTY_MOUSE_BUTTON_MIDDLE: c_int = 3;
/// La rueda hacia arriba (64 en el protocolo) y hacia abajo (65).
pub const GHOSTTY_MOUSE_BUTTON_FOUR: c_int = 4;
pub const GHOSTTY_MOUSE_BUTTON_FIVE: c_int = 5;
pub const GHOSTTY_MOUSE_ENCODER_OPT_SIZE: c_int = 2;
pub const GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: c_int = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyMousePosition {
    pub x: f32,
    pub y: f32,
}

/// Con tamaño (mouse/encoder.h:73-100).
#[repr(C)]
pub struct GhosttyMouseEncoderSize {
    pub size: usize,
    pub screen_width: u32,
    pub screen_height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub padding_top: u32,
    pub padding_bottom: u32,
    pub padding_right: u32,
    pub padding_left: u32,
}

/// Bool del terminal: algún programa pidió el ratón (X10, normal, botón o cualquiera).
pub const GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING: c_int = 11;
/// `GhosttyTerminalScreen`: PRIMARY 0, ALTERNATE 1.
pub const GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN: c_int = 6;
pub const GHOSTTY_TERMINAL_SCREEN_ALTERNATE: c_int = 1;
pub const GHOSTTY_MODE_ALT_SCROLL: GhosttyMode = 1007;

unsafe extern "C" {
    pub fn ghostty_mouse_encoder_new(
        allocator: *const c_void,
        encoder: *mut GhosttyMouseEncoder,
    ) -> GhosttyResult;
    pub fn ghostty_mouse_encoder_free(encoder: GhosttyMouseEncoder);
    pub fn ghostty_mouse_encoder_setopt(
        encoder: GhosttyMouseEncoder,
        option: c_int,
        value: *const c_void,
    );
    pub fn ghostty_mouse_encoder_setopt_from_terminal(
        encoder: GhosttyMouseEncoder,
        terminal: GhosttyTerminal,
    );
    pub fn ghostty_mouse_encoder_encode(
        encoder: GhosttyMouseEncoder,
        event: GhosttyMouseEvent,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_mouse_event_new(
        allocator: *const c_void,
        event: *mut GhosttyMouseEvent,
    ) -> GhosttyResult;
    pub fn ghostty_mouse_event_free(event: GhosttyMouseEvent);
    pub fn ghostty_mouse_event_set_action(event: GhosttyMouseEvent, action: c_int);
    pub fn ghostty_mouse_event_set_button(event: GhosttyMouseEvent, button: c_int);
    pub fn ghostty_mouse_event_clear_button(event: GhosttyMouseEvent);
    pub fn ghostty_mouse_event_set_mods(event: GhosttyMouseEvent, mods: u16);
    pub fn ghostty_mouse_event_set_position(event: GhosttyMouseEvent, pos: GhosttyMousePosition);
}

// Selección (point.h, grid_ref.h, selection.h).
pub const GHOSTTY_NO_VALUE: GhosttyResult = -4;
pub const GHOSTTY_POINT_TAG_ACTIVE: c_int = 0;
pub const GHOSTTY_POINT_TAG_VIEWPORT: c_int = 1;
/// Recibe un `GhosttySelection*` y lo copia; NULL la quita.
pub const GHOSTTY_TERMINAL_OPT_SELECTION: c_int = 21;
pub const GHOSTTY_FORMATTER_FORMAT_PLAIN: c_int = 0;
pub const GHOSTTY_FORMATTER_FORMAT_VT: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyPointCoordinate {
    pub x: u16,
    pub y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union GhosttyPointValue {
    pub coordinate: GhosttyPointCoordinate,
    pub _padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyPoint {
    pub tag: c_int,
    pub value: GhosttyPointValue,
}

/// Con tamaño. Sin rastrear: vale hasta la siguiente llamada que modifique el terminal.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttyGridRef {
    pub size: usize,
    pub node: *mut c_void,
    pub x: u16,
    pub y: u16,
}

/// Con tamaño; los extremos son inclusivos y pueden venir en cualquier orden.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GhosttySelection {
    pub size: usize,
    pub start: GhosttyGridRef,
    pub end: GhosttyGridRef,
    pub rectangle: bool,
}

/// Con tamaño; sin fronteras propias usa las de Ghostty.
#[repr(C)]
pub struct GhosttyTerminalSelectWordOptions {
    pub size: usize,
    pub grid_ref: GhosttyGridRef,
    pub boundary_codepoints: *const u32,
    pub boundary_codepoints_len: usize,
}

/// Con tamaño; sin espacios propios usa los de Ghostty.
#[repr(C)]
pub struct GhosttyTerminalSelectLineOptions {
    pub size: usize,
    pub grid_ref: GhosttyGridRef,
    pub whitespace: *const u32,
    pub whitespace_len: usize,
    pub semantic_prompt_boundary: bool,
}

/// Con tamaño; `selection` NULL es la selección activa.
#[repr(C)]
pub struct GhosttyTerminalSelectionFormatOptions {
    pub size: usize,
    pub emit: c_int,
    pub unwrap: bool,
    pub trim: bool,
    pub selection: *const GhosttySelection,
}

unsafe extern "C" {
    pub fn ghostty_terminal_grid_ref(
        terminal: GhosttyTerminal,
        point: GhosttyPoint,
        out_ref: *mut GhosttyGridRef,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_select_all(
        terminal: GhosttyTerminal,
        out: *mut GhosttySelection,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_select_word(
        terminal: GhosttyTerminal,
        options: *const GhosttyTerminalSelectWordOptions,
        out: *mut GhosttySelection,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_select_line(
        terminal: GhosttyTerminal,
        options: *const GhosttyTerminalSelectLineOptions,
        out: *mut GhosttySelection,
    ) -> GhosttyResult;
    pub fn ghostty_terminal_selection_format_alloc(
        terminal: GhosttyTerminal,
        allocator: *const c_void,
        options: GhosttyTerminalSelectionFormatOptions,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> GhosttyResult;
    pub fn ghostty_free(allocator: *const c_void, ptr: *mut u8, len: usize);
}

// Referencias rastreadas (grid_ref_tracked.h, terminal.h:3387-3413): siguen a su celda cuando
// el contenido sube, se reacomoda o se recorta el historial.
pub type GhosttyTrackedGridRef = *mut c_void;
/// `size_t*`; recorta por páginas enteras (terminal.h:2236-2257).
#[cfg(test)]
pub const GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES: c_int = 28;

unsafe extern "C" {
    pub fn ghostty_terminal_grid_ref_track(
        terminal: GhosttyTerminal,
        point: GhosttyPoint,
        out_ref: *mut GhosttyTrackedGridRef,
    ) -> GhosttyResult;
    /// Acepta NULL, y también se puede llamar después de liberar el terminal.
    pub fn ghostty_tracked_grid_ref_free(tracked: GhosttyTrackedGridRef);
    /// Una copia sin rastrear de dónde está ahora; NO_VALUE si su lugar se descartó.
    pub fn ghostty_tracked_grid_ref_snapshot(
        tracked: GhosttyTrackedGridRef,
        out_ref: *mut GhosttyGridRef,
    ) -> GhosttyResult;
}

// Historial (terminal.h:290-363, 2572-2579, 2923, 3127).
pub const GHOSTTY_SCROLL_VIEWPORT_TOP: c_int = 0;
pub const GHOSTTY_SCROLL_VIEWPORT_DELTA: c_int = 2;
/// `uint16_t`, columna del cursor.
pub const GHOSTTY_TERMINAL_DATA_CURSOR_X: c_int = 3;
/// `uint16_t`, fila del cursor dentro del área activa.
pub const GHOSTTY_TERMINAL_DATA_CURSOR_Y: c_int = 4;
pub const GHOSTTY_TERMINAL_DATA_VT_GROUND: c_int = 38;

unsafe extern "C" {
    /// SUCCESS si llegó a ground (`out_consumed` incluye el byte que llega); NO_VALUE si se
    /// consumió todo sin llegar.
    pub fn ghostty_terminal_vt_write_until_ground(
        terminal: GhosttyTerminal,
        data: *const u8,
        len: usize,
        out_consumed: *mut usize,
    ) -> GhosttyResult;
}

// Imágenes de kitty: lo de `terminal.h`, `sys.h`, `build_info.h` y `kitty_graphics.h` que usa `imagenes`.

/// Recibe un `uint64_t*`: los bytes que puede guardar cada pantalla. Cero apaga el protocolo.
pub const GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT: c_int = 15;
/// Recibe un `bool*`.
pub const GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_FILE: c_int = 16;
/// Recibe un `GhosttyString*`: la única carpeta de donde se leen archivos temporales.
pub const GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_TEMP_FILE: c_int = 17;
/// Recibe un `bool*`.
pub const GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_MEDIUM_SHARED_MEM: c_int = 18;
/// Escribe un `GhosttyKittyGraphics`.
pub const GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS: c_int = 30;

// build_info.h
pub const GHOSTTY_BUILD_INFO_KITTY_GRAPHICS: c_int = 2;

// sys.h
pub const GHOSTTY_SYS_OPT_DECODE_PNG: c_int = 1;

/// Una imagen decodificada: RGBA8, fila por fila, `data` reservado con el asignador que pasa la biblioteca.
#[repr(C)]
pub struct GhosttySysImage {
    pub width: u32,
    pub height: u32,
    pub data: *mut u8,
    pub data_len: usize,
}

/// `const GhosttyAllocator*`: no se lee, solo se le devuelve a `ghostty_alloc`.
pub type GhosttyAllocatorRef = *const c_void;

pub type GhosttySysDecodePngFn = unsafe extern "C" fn(
    userdata: *mut c_void,
    allocator: GhosttyAllocatorRef,
    data: *const u8,
    data_len: usize,
    out: *mut GhosttySysImage,
) -> bool;

// kitty_graphics.h
pub type GhosttyKittyGraphics = *mut c_void;
pub type GhosttyKittyGraphicsImage = *const c_void;
pub type GhosttyKittyGraphicsPlacementIterator = *mut c_void;

pub const GHOSTTY_KITTY_GRAPHICS_DATA_PLACEMENT_ITERATOR: c_int = 1;
pub const GHOSTTY_KITTY_GRAPHICS_DATA_GENERATION: c_int = 2;

pub const GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_IMAGE_ID: c_int = 1;
pub const GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_IS_VIRTUAL: c_int = 3;
pub const GHOSTTY_KITTY_GRAPHICS_PLACEMENT_DATA_Z: c_int = 12;

pub const GHOSTTY_KITTY_IMAGE_FORMAT_RGB: c_int = 0;
pub const GHOSTTY_KITTY_IMAGE_FORMAT_RGBA: c_int = 1;
pub const GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA: c_int = 3;
pub const GHOSTTY_KITTY_IMAGE_FORMAT_GRAY: c_int = 4;

pub const GHOSTTY_KITTY_IMAGE_DATA_WIDTH: c_int = 3;
pub const GHOSTTY_KITTY_IMAGE_DATA_HEIGHT: c_int = 4;
pub const GHOSTTY_KITTY_IMAGE_DATA_FORMAT: c_int = 5;
pub const GHOSTTY_KITTY_IMAGE_DATA_DATA_PTR: c_int = 7;
pub const GHOSTTY_KITTY_IMAGE_DATA_DATA_LEN: c_int = 8;
pub const GHOSTTY_KITTY_IMAGE_DATA_GENERATION: c_int = 9;

/// Estructura con tamaño: `size` va puesto antes de la llamada.
#[repr(C)]
#[derive(Default)]
pub struct GhosttyKittyGraphicsPlacementRenderInfo {
    pub size: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub grid_cols: u32,
    pub grid_rows: u32,
    pub viewport_col: i32,
    pub viewport_row: i32,
    pub viewport_visible: bool,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
}

unsafe extern "C" {
    pub fn ghostty_build_info(data: c_int, out: *mut c_void) -> GhosttyResult;
    pub fn ghostty_sys_set(option: c_int, value: *const c_void) -> GhosttyResult;
    pub fn ghostty_alloc(allocator: GhosttyAllocatorRef, len: usize) -> *mut u8;
    pub fn ghostty_kitty_graphics_get(
        graphics: GhosttyKittyGraphics,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_kitty_graphics_image(
        graphics: GhosttyKittyGraphics,
        image_id: u32,
    ) -> GhosttyKittyGraphicsImage;
    pub fn ghostty_kitty_graphics_image_get(
        image: GhosttyKittyGraphicsImage,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_kitty_graphics_placement_iterator_new(
        allocator: *const c_void,
        out: *mut GhosttyKittyGraphicsPlacementIterator,
    ) -> GhosttyResult;
    pub fn ghostty_kitty_graphics_placement_iterator_free(
        iterator: GhosttyKittyGraphicsPlacementIterator,
    );
    pub fn ghostty_kitty_graphics_placement_next(
        iterator: GhosttyKittyGraphicsPlacementIterator,
    ) -> bool;
    pub fn ghostty_kitty_graphics_placement_get(
        iterator: GhosttyKittyGraphicsPlacementIterator,
        data: c_int,
        out: *mut c_void,
    ) -> GhosttyResult;
    pub fn ghostty_kitty_graphics_placement_render_info(
        iterator: GhosttyKittyGraphicsPlacementIterator,
        image: GhosttyKittyGraphicsImage,
        terminal: GhosttyTerminal,
        out: *mut GhosttyKittyGraphicsPlacementRenderInfo,
    ) -> GhosttyResult;
}
