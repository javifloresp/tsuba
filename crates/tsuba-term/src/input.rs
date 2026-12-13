//! Lo que la app manda como entrada (teclas) y los tipos con que se codifica. Codificar depende del
//! estado del terminal (DECCKM, Kitty, 2004, 1004), así que lo hace el hilo del panel con su `Vt`.

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

/// Tecla física según el `code` de W3C. Copia literal de `GhosttyKey` (key/event.h:96-301), en el
/// mismo orden: el enum de C cuenta desde 0 sin valores explícitos, así que el orden es el valor.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    Unidentified = 0,
    Backquote,
    Backslash,
    BracketLeft,
    BracketRight,
    Comma,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Equal,
    IntlBackslash,
    IntlRo,
    IntlYen,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Minus,
    Period,
    Quote,
    Semicolon,
    Slash,
    AltLeft,
    AltRight,
    Backspace,
    CapsLock,
    ContextMenu,
    ControlLeft,
    ControlRight,
    Enter,
    MetaLeft,
    MetaRight,
    ShiftLeft,
    ShiftRight,
    Space,
    Tab,
    Convert,
    KanaMode,
    NonConvert,
    Delete,
    End,
    Help,
    Home,
    Insert,
    PageDown,
    PageUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    NumLock,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadBackspace,
    NumpadClear,
    NumpadClearEntry,
    NumpadComma,
    NumpadDecimal,
    NumpadDivide,
    NumpadEnter,
    NumpadEqual,
    NumpadMemoryAdd,
    NumpadMemoryClear,
    NumpadMemoryRecall,
    NumpadMemoryStore,
    NumpadMemorySubtract,
    NumpadMultiply,
    NumpadParenLeft,
    NumpadParenRight,
    NumpadSubtract,
    NumpadSeparator,
    NumpadUp,
    NumpadDown,
    NumpadRight,
    NumpadLeft,
    NumpadBegin,
    NumpadHome,
    NumpadEnd,
    NumpadInsert,
    NumpadDelete,
    NumpadPageUp,
    NumpadPageDown,
    Escape,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    F25,
    Fn,
    FnLock,
    PrintScreen,
    ScrollLock,
    Pause,
    BrowserBack,
    BrowserFavorites,
    BrowserForward,
    BrowserHome,
    BrowserRefresh,
    BrowserSearch,
    BrowserStop,
    Eject,
    LaunchApp1,
    LaunchApp2,
    LaunchMail,
    MediaPlayPause,
    MediaSelect,
    MediaStop,
    MediaTrackNext,
    MediaTrackPrevious,
    Power,
    Sleep,
    AudioVolumeDown,
    AudioVolumeMute,
    AudioVolumeUp,
    WakeUp,
    Copy,
    Cut,
    Paste,
}

impl Key {
    /// Shift, Control, Alt o Meta de cualquier lado, como `Key.modifier()` de Ghostty
    /// (input/key.zig:420-433).
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Key::ShiftLeft
                | Key::ShiftRight
                | Key::ControlLeft
                | Key::ControlRight
                | Key::AltLeft
                | Key::AltRight
                | Key::MetaLeft
                | Key::MetaRight
        )
    }
}

// Puntos de referencia del conteo (key/event.h): si alguno falla, el orden se desfasó.
const _: () = {
    assert!(Key::A as i32 == 20);
    assert!(Key::Enter as i32 == 58);
    assert!(Key::Escape as i32 == 120);
    assert!(Key::F1 as i32 == 121);
    assert!(Key::Paste as i32 == 175);
};

/// Modificadores con los bits de `GhosttyMods` (key/event.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Mods(pub u16);

impl Mods {
    pub const SHIFT: u16 = 1;
    pub const CTRL: u16 = 2;
    pub const ALT: u16 = 4;
    pub const SUPER: u16 = 8;
}

/// En el mismo orden que `GhosttyKeyAction`: RELEASE 0, PRESS 1, REPEAT 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    Release,
    Press,
    Repeat,
}

/// Una tecla tal como la ve la app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyInput {
    pub key: Key,
    pub mods: Mods,
    pub action: KeyAction,
    /// Lo que escribe la tecla con el layout, **antes** de aplicar Ctrl o Meta. Nunca lleva
    /// controles C0, DEL ni U+F700–F8FF (event.h:430-447): la app los filtra.
    pub text: Option<SmolStr>,
    /// El carácter de la tecla sin Shift en el layout.
    pub unshifted: Option<char>,
}

/// Botón del ratón. La rueda no es un botón aquí: llega como `WheelInput`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

/// Un evento del ratón sobre el panel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MouseInput {
    pub action: MouseAction,
    /// El botón que se aprieta o se suelta; en `Motion`, el que sigue apretado (o ninguno).
    pub button: Option<MouseButton>,
    /// Columna y fila de la vista.
    pub cell: (u16, u16),
    /// Posición en píxeles físicos desde la esquina del panel, sin relleno.
    pub px: (f32, f32),
    pub mods: Mods,
    /// 1, 2 o 3: clic, doble clic (palabra) o triple clic (línea).
    pub clicks: u8,
}

/// Un movimiento de la rueda, ya convertido a líneas.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WheelInput {
    /// Negativo es hacia el historial (arriba).
    pub lines: i32,
    pub cell: (u16, u16),
    pub px: (f32, f32),
    pub mods: Mods,
}

/// El texto podría inyectar órdenes (un salto de línea sin pegado entre corchetes, o el cierre
/// `ESC[201~` con él). No se escribió nada; se pega con `force` si la persona confirma.
#[derive(Debug, PartialEq, Eq)]
pub struct PasteRejected;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::HUESO;
    use crate::vt::{GridSize, Vt};

    fn vt() -> Vt {
        let size = GridSize {
            cols: 80,
            rows: 24,
            cell_w: 8,
            cell_h: 16,
        };
        Vt::new(size, &HUESO).unwrap()
    }

    fn press(key: Key, mods: u16, text: Option<&str>, unshifted: Option<char>) -> KeyInput {
        KeyInput {
            key,
            mods: Mods(mods),
            action: KeyAction::Press,
            text: text.map(SmolStr::new),
            unshifted,
        }
    }

    fn plain(key: Key) -> KeyInput {
        press(key, 0, None, None)
    }

    #[test]
    fn enter_and_arrows() {
        let mut vt = vt();
        assert_eq!(vt.encode_key(&plain(Key::Enter)), b"\r");
        assert_eq!(vt.encode_key(&plain(Key::ArrowUp)), b"\x1b[A");
        // DECCKM: el codificador copia el modo del terminal en cada tecla.
        vt.write(b"\x1b[?1h");
        assert_eq!(vt.encode_key(&plain(Key::ArrowUp)), b"\x1bOA");
    }

    #[test]
    fn ctrl_and_alt() {
        let mut vt = vt();
        let ctrl_c = press(Key::C, Mods::CTRL, None, Some('c'));
        assert_eq!(vt.encode_key(&ctrl_c), [0x03]);
        let alt_x = press(Key::X, Mods::ALT, Some("x"), Some('x'));
        // En macOS, Option no es Alt (MACOS_OPTION_AS_ALT en FALSE): el texto ya es el que
        // compuso el sistema, así que sale tal cual y Option sigue escribiendo «≈», «ñ» o acentos.
        // En Linux, Alt antepone ESC (modo 1036, encendido de fábrica).
        #[cfg(target_os = "macos")]
        {
            assert_eq!(vt.encode_key(&alt_x), b"x");
            let option_x = press(Key::X, Mods::ALT, Some("≈"), Some('x'));
            assert_eq!(vt.encode_key(&option_x), "≈".as_bytes());
        }
        #[cfg(not(target_os = "macos"))]
        assert_eq!(vt.encode_key(&alt_x), b"\x1bx");
    }

    #[test]
    fn named_keys() {
        let mut vt = vt();
        for (key, mods, want) in [
            (Key::Home, 0, &b"\x1b[H"[..]),
            (Key::End, 0, b"\x1b[F"),
            (Key::PageUp, 0, b"\x1b[5~"),
            (Key::Delete, 0, b"\x1b[3~"),
            (Key::F5, 0, b"\x1b[15~"),
            (Key::Tab, Mods::SHIFT, b"\x1b[Z"),
        ] {
            assert_eq!(
                vt.encode_key(&press(key, mods, None, None)),
                want,
                "{key:?}"
            );
        }
    }

    #[test]
    fn bare_modifier_sends_nothing() {
        let mut vt = vt();
        let shift = press(Key::ShiftLeft, Mods::SHIFT, None, None);
        assert!(vt.encode_key(&shift).is_empty());
    }

    #[test]
    fn kitty_flags_follow_the_program() {
        let mut vt = vt();
        assert_eq!(vt.encode_key(&plain(Key::Escape)), b"\x1b");
        // CSI > 1 u: el programa pide «desambiguar».
        vt.write(b"\x1b[>1u");
        assert_eq!(vt.encode_key(&plain(Key::Escape)), b"\x1b[27u");
    }

    /// En un teclado latinoamericano «:» es ⇧ y punto, y «/», ⇧7: un programa que pidió el protocolo de Kitty, como
    /// nvim, no puede saberlo. Lo que ya es texto llega como texto.
    #[test]
    fn what_shift_types_arrives_as_text() {
        let teclas = [
            (press(Key::Period, Mods::SHIFT, Some(":"), Some('.')), ":"),
            (press(Key::Digit7, Mods::SHIFT, Some("/"), Some('7')), "/"),
            (press(Key::A, Mods::SHIFT, Some("A"), Some('a')), "A"),
            (
                press(Key::Semicolon, Mods::SHIFT, Some("Ñ"), Some('ñ')),
                "Ñ",
            ),
        ];
        for modo in ["", "\x1b[>1u", "\x1b[>3u"] {
            let mut vt = vt();
            vt.write(modo.as_bytes());
            for (tecla, texto) in &teclas {
                let sale = String::from_utf8(vt.encode_key(tecla)).unwrap();
                assert_eq!(sale, *texto, "{modo:?}");
            }
        }
        // Lo demás sigue diciendo sus modificadores.
        let mut vt = vt();
        vt.write(b"\x1b[>1u");
        let enter = press(Key::Enter, Mods::SHIFT, None, None);
        assert_eq!(vt.encode_key(&enter), b"\x1b[13;2u");
        let ctrl = press(Key::Period, Mods::CTRL | Mods::SHIFT, Some(":"), Some('.'));
        assert_eq!(vt.encode_key(&ctrl), b"\x1b[46;6u");
    }

    /// En la Mac, ⌥ también escribe: «@», «{» o «\\», según el teclado.
    #[cfg(target_os = "macos")]
    #[test]
    fn what_option_types_arrives_as_text() {
        let mut vt = vt();
        vt.write(b"\x1b[>1u");
        let arroba = press(Key::Q, Mods::ALT, Some("@"), Some('q'));
        assert_eq!(vt.encode_key(&arroba), b"@");
        let izquierda = press(Key::ArrowLeft, Mods::ALT, None, None);
        assert_eq!(vt.encode_key(&izquierda), b"\x1b[1;3D");
        // En el teclado latinoamericano, ⌥ con una letra es como se escriben «@» y «{»: sigue siendo texto.
        for (tecla, texto, sin) in [
            (Key::Q, "@", 'q'),
            (Key::Quote, "{", '\''),
            (Key::X, "≈", 'x'),
        ] {
            let letra = press(tecla, Mods::ALT, Some(texto), Some(sin));
            assert_eq!(vt.encode_key(&letra), texto.as_bytes());
        }
    }

    /// El espacio no es texto que gaste ⇧ ni ⌥: nvim distingue `<S-Space>` y `<M-Space>`.
    #[test]
    fn shift_and_option_space_keep_their_modifiers() {
        let mut vt = vt();
        vt.write(b"\x1b[>1u");
        let shift = press(Key::Space, Mods::SHIFT, Some(" "), Some(' '));
        assert_eq!(vt.encode_key(&shift), b"\x1b[32;2u");
        // En la Mac, ⌥+espacio escribe un espacio que no corta la línea; en Linux, un espacio.
        for texto in [" ", "\u{a0}"] {
            let alt = press(Key::Space, Mods::ALT, Some(texto), Some(' '));
            assert_eq!(vt.encode_key(&alt), b"\x1b[32;3u", "{texto:?}");
        }
    }

    #[test]
    fn bracketed_paste() {
        let mut vt = vt();
        vt.write(b"\x1b[?2004h");
        assert_eq!(vt.paste("a\nb", false), Ok(()));
        assert_eq!(vt.take_pty_output(), b"\x1b[200~a\nb\x1b[201~");
    }

    #[test]
    fn plain_paste_rejects_newline_unless_forced() {
        let mut vt = vt();
        assert_eq!(vt.paste("ls\n", false), Err(PasteRejected));
        assert!(vt.take_pty_output().is_empty(), "rechazado no escribe nada");
        assert_eq!(vt.paste("ls\n", true), Ok(()));
        assert_eq!(vt.take_pty_output(), b"ls\r");
    }

    #[test]
    fn paste_with_end_marker_is_rejected() {
        let mut vt = vt();
        vt.write(b"\x1b[?2004h");
        assert_eq!(vt.paste("x\x1b[201~rm", false), Err(PasteRejected));
        assert!(vt.take_pty_output().is_empty());
        // Forzado tampoco se sale de los corchetes: el ESC de adentro se vuelve espacio.
        assert_eq!(vt.paste("x\x1b[201~rm", true), Ok(()));
        assert_eq!(vt.take_pty_output(), b"\x1b[200~x [201~rm\x1b[201~");
    }

    #[test]
    fn focus_only_when_asked() {
        let mut vt = vt();
        vt.focus(true);
        assert!(vt.take_pty_output().is_empty());
        vt.write(b"\x1b[?1004h");
        vt.focus(true);
        assert_eq!(vt.take_pty_output(), b"\x1b[I");
        vt.focus(false);
        assert_eq!(vt.take_pty_output(), b"\x1b[O");
    }

    #[test]
    fn key_input_roundtrips_serde() {
        let k = press(Key::Paste, Mods::CTRL | Mods::SHIFT, Some("ñ"), Some('n'));
        let back: KeyInput = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
        assert_eq!(back, k);
    }
}
