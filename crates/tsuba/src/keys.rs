//! Un evento de teclado de Iced convertido a la `KeyInput` que codifica el hilo del panel.

use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{self, Modifiers};
use smol_str::SmolStr;
use tsuba_term::{Key, KeyAction, KeyInput, Mods};

/// `None` para `ModifiersChanged`: el estado de los modificadores ya viaja en cada tecla.
pub fn key_input(ev: &keyboard::Event) -> Option<KeyInput> {
    let (key, physical_key, modifiers, text, action) = match ev {
        keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            text,
            repeat,
            ..
        } => {
            let action = if *repeat {
                KeyAction::Repeat
            } else {
                KeyAction::Press
            };
            (key, physical_key, *modifiers, text.as_deref(), action)
        }
        keyboard::Event::KeyReleased {
            key,
            physical_key,
            modifiers,
            ..
        } => (key, physical_key, *modifiers, None, KeyAction::Release),
        keyboard::Event::ModifiersChanged(_) => return None,
    };
    Some(KeyInput {
        key: physical(physical_key),
        mods: mods(modifiers),
        action,
        text: text.and_then(printable),
        unshifted: match key {
            keyboard::Key::Character(c) => c.chars().next(),
            _ => None,
        },
    })
}

/// Iced da el texto con todos los modificadores; el codificador lo quiere sin controles C0, sin DEL y
/// sin el rango U+F700–F8FF que AppKit usa para las teclas de función (event.h:430-447). Iced ya
/// filtra el uso privado, pero ese filtro es suyo y puede cambiar.
fn printable(text: &str) -> Option<SmolStr> {
    let kept: SmolStr = text
        .chars()
        .filter(|&c| !(c < '\u{20}' || c == '\u{7f}' || ('\u{F700}'..='\u{F8FF}').contains(&c)))
        .collect();
    (!kept.is_empty()).then_some(kept)
}

pub fn mods(m: Modifiers) -> Mods {
    let mut bits = 0;
    for (on, bit) in [
        (m.shift(), Mods::SHIFT),
        (m.control(), Mods::CTRL),
        (m.alt(), Mods::ALT),
        (m.logo(), Mods::SUPER),
    ] {
        if on {
            bits |= bit;
        }
    }
    Mods(bits)
}

/// Cada `Code` de W3C al `Key` de Ghostty del mismo nombre.
fn physical(p: &Physical) -> Key {
    let Physical::Code(code) = p else {
        return Key::Unidentified;
    };
    match code {
        Code::KeyA => Key::A,
        Code::KeyB => Key::B,
        Code::KeyC => Key::C,
        Code::KeyD => Key::D,
        Code::KeyE => Key::E,
        Code::KeyF => Key::F,
        Code::KeyG => Key::G,
        Code::KeyH => Key::H,
        Code::KeyI => Key::I,
        Code::KeyJ => Key::J,
        Code::KeyK => Key::K,
        Code::KeyL => Key::L,
        Code::KeyM => Key::M,
        Code::KeyN => Key::N,
        Code::KeyO => Key::O,
        Code::KeyP => Key::P,
        Code::KeyQ => Key::Q,
        Code::KeyR => Key::R,
        Code::KeyS => Key::S,
        Code::KeyT => Key::T,
        Code::KeyU => Key::U,
        Code::KeyV => Key::V,
        Code::KeyW => Key::W,
        Code::KeyX => Key::X,
        Code::KeyY => Key::Y,
        Code::KeyZ => Key::Z,
        Code::Backquote => Key::Backquote,
        Code::Backslash => Key::Backslash,
        Code::BracketLeft => Key::BracketLeft,
        Code::BracketRight => Key::BracketRight,
        Code::Comma => Key::Comma,
        Code::Digit0 => Key::Digit0,
        Code::Digit1 => Key::Digit1,
        Code::Digit2 => Key::Digit2,
        Code::Digit3 => Key::Digit3,
        Code::Digit4 => Key::Digit4,
        Code::Digit5 => Key::Digit5,
        Code::Digit6 => Key::Digit6,
        Code::Digit7 => Key::Digit7,
        Code::Digit8 => Key::Digit8,
        Code::Digit9 => Key::Digit9,
        Code::Equal => Key::Equal,
        Code::IntlBackslash => Key::IntlBackslash,
        Code::IntlRo => Key::IntlRo,
        Code::IntlYen => Key::IntlYen,
        Code::Minus => Key::Minus,
        Code::Period => Key::Period,
        Code::Quote => Key::Quote,
        Code::Semicolon => Key::Semicolon,
        Code::Slash => Key::Slash,
        Code::AltLeft => Key::AltLeft,
        Code::AltRight => Key::AltRight,
        Code::Backspace => Key::Backspace,
        Code::CapsLock => Key::CapsLock,
        Code::ContextMenu => Key::ContextMenu,
        Code::ControlLeft => Key::ControlLeft,
        Code::ControlRight => Key::ControlRight,
        Code::Enter => Key::Enter,
        Code::ShiftLeft => Key::ShiftLeft,
        Code::ShiftRight => Key::ShiftRight,
        Code::Space => Key::Space,
        Code::Tab => Key::Tab,
        Code::Convert => Key::Convert,
        Code::KanaMode => Key::KanaMode,
        Code::NonConvert => Key::NonConvert,
        Code::Delete => Key::Delete,
        Code::End => Key::End,
        Code::Help => Key::Help,
        Code::Home => Key::Home,
        Code::Insert => Key::Insert,
        Code::PageDown => Key::PageDown,
        Code::PageUp => Key::PageUp,
        Code::ArrowDown => Key::ArrowDown,
        Code::ArrowLeft => Key::ArrowLeft,
        Code::ArrowRight => Key::ArrowRight,
        Code::ArrowUp => Key::ArrowUp,
        Code::NumLock => Key::NumLock,
        Code::Numpad0 => Key::Numpad0,
        Code::Numpad1 => Key::Numpad1,
        Code::Numpad2 => Key::Numpad2,
        Code::Numpad3 => Key::Numpad3,
        Code::Numpad4 => Key::Numpad4,
        Code::Numpad5 => Key::Numpad5,
        Code::Numpad6 => Key::Numpad6,
        Code::Numpad7 => Key::Numpad7,
        Code::Numpad8 => Key::Numpad8,
        Code::Numpad9 => Key::Numpad9,
        Code::NumpadAdd => Key::NumpadAdd,
        Code::NumpadBackspace => Key::NumpadBackspace,
        Code::NumpadClear => Key::NumpadClear,
        Code::NumpadClearEntry => Key::NumpadClearEntry,
        Code::NumpadComma => Key::NumpadComma,
        Code::NumpadDecimal => Key::NumpadDecimal,
        Code::NumpadDivide => Key::NumpadDivide,
        Code::NumpadEnter => Key::NumpadEnter,
        Code::NumpadEqual => Key::NumpadEqual,
        Code::NumpadMemoryAdd => Key::NumpadMemoryAdd,
        Code::NumpadMemoryClear => Key::NumpadMemoryClear,
        Code::NumpadMemoryRecall => Key::NumpadMemoryRecall,
        Code::NumpadMemoryStore => Key::NumpadMemoryStore,
        Code::NumpadMemorySubtract => Key::NumpadMemorySubtract,
        Code::NumpadMultiply => Key::NumpadMultiply,
        Code::NumpadParenLeft => Key::NumpadParenLeft,
        Code::NumpadParenRight => Key::NumpadParenRight,
        Code::NumpadSubtract => Key::NumpadSubtract,
        Code::Escape => Key::Escape,
        Code::F1 => Key::F1,
        Code::F2 => Key::F2,
        Code::F3 => Key::F3,
        Code::F4 => Key::F4,
        Code::F5 => Key::F5,
        Code::F6 => Key::F6,
        Code::F7 => Key::F7,
        Code::F8 => Key::F8,
        Code::F9 => Key::F9,
        Code::F10 => Key::F10,
        Code::F11 => Key::F11,
        Code::F12 => Key::F12,
        Code::F13 => Key::F13,
        Code::F14 => Key::F14,
        Code::F15 => Key::F15,
        Code::F16 => Key::F16,
        Code::F17 => Key::F17,
        Code::F18 => Key::F18,
        Code::F19 => Key::F19,
        Code::F20 => Key::F20,
        Code::F21 => Key::F21,
        Code::F22 => Key::F22,
        Code::F23 => Key::F23,
        Code::F24 => Key::F24,
        Code::F25 => Key::F25,
        Code::Fn => Key::Fn,
        Code::FnLock => Key::FnLock,
        Code::PrintScreen => Key::PrintScreen,
        Code::ScrollLock => Key::ScrollLock,
        Code::Pause => Key::Pause,
        Code::BrowserBack => Key::BrowserBack,
        Code::BrowserFavorites => Key::BrowserFavorites,
        Code::BrowserForward => Key::BrowserForward,
        Code::BrowserHome => Key::BrowserHome,
        Code::BrowserRefresh => Key::BrowserRefresh,
        Code::BrowserSearch => Key::BrowserSearch,
        Code::BrowserStop => Key::BrowserStop,
        Code::Eject => Key::Eject,
        Code::LaunchApp1 => Key::LaunchApp1,
        Code::LaunchApp2 => Key::LaunchApp2,
        Code::LaunchMail => Key::LaunchMail,
        Code::MediaPlayPause => Key::MediaPlayPause,
        Code::MediaSelect => Key::MediaSelect,
        Code::MediaStop => Key::MediaStop,
        Code::MediaTrackNext => Key::MediaTrackNext,
        Code::MediaTrackPrevious => Key::MediaTrackPrevious,
        Code::Power => Key::Power,
        Code::Sleep => Key::Sleep,
        Code::AudioVolumeDown => Key::AudioVolumeDown,
        Code::AudioVolumeMute => Key::AudioVolumeMute,
        Code::AudioVolumeUp => Key::AudioVolumeUp,
        Code::WakeUp => Key::WakeUp,
        Code::Copy => Key::Copy,
        Code::Cut => Key::Cut,
        Code::Paste => Key::Paste,
        // winit las llama Super; W3C y Ghostty, Meta.
        Code::SuperLeft => Key::MetaLeft,
        Code::SuperRight => Key::MetaRight,
        // Las que Ghostty no tiene: Lang1–5, F26–F35, NumpadHash, NumpadStar, Meta y Hyper heredadas, etc.
        _ => Key::Unidentified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::Named;
    use iced::keyboard::{Event, Key as IcedKey, Location};

    fn press(
        code: Code,
        key: IcedKey,
        modifiers: Modifiers,
        text: Option<&str>,
        repeat: bool,
    ) -> Event {
        Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat,
        }
    }

    fn code_to_key(code: Code) -> Key {
        key_input(&press(
            code,
            IcedKey::Unidentified,
            Modifiers::empty(),
            None,
            false,
        ))
        .unwrap()
        .key
    }

    #[test]
    fn maps_physical_codes() {
        assert_eq!(code_to_key(Code::KeyA), Key::A);
        assert_eq!(code_to_key(Code::KeyZ), Key::Z);
        assert_eq!(code_to_key(Code::Enter), Key::Enter);
        assert_eq!(code_to_key(Code::ArrowUp), Key::ArrowUp);
        assert_eq!(code_to_key(Code::F5), Key::F5);
        assert_eq!(code_to_key(Code::NumpadEnter), Key::NumpadEnter);
        assert_eq!(code_to_key(Code::Digit7), Key::Digit7);
        assert_eq!(code_to_key(Code::Escape), Key::Escape);
        // winit llama Super a lo que W3C y Ghostty llaman Meta.
        assert_eq!(code_to_key(Code::SuperLeft), Key::MetaLeft);
        assert_eq!(code_to_key(Code::SuperRight), Key::MetaRight);
        // Lo que Ghostty no tiene queda sin identificar.
        assert_eq!(code_to_key(Code::F30), Key::Unidentified);
        let unknown = Event::KeyPressed {
            key: IcedKey::Unidentified,
            modified_key: IcedKey::Unidentified,
            physical_key: Physical::Unidentified(keyboard::key::NativeCode::MacOS(0xff)),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        };
        assert_eq!(key_input(&unknown).unwrap().key, Key::Unidentified);
    }

    #[test]
    fn ctrl_text_is_dropped() {
        let ev = press(
            Code::KeyC,
            IcedKey::Character("c".into()),
            Modifiers::CTRL,
            Some("\u{3}"),
            false,
        );
        let k = key_input(&ev).unwrap();
        assert_eq!(k.key, Key::C);
        assert_eq!(k.text, None);
        assert_eq!(k.unshifted, Some('c'));
        assert_eq!(k.mods, Mods(Mods::CTRL));
        assert_eq!(k.action, KeyAction::Press);

        // DEL y los saltos tampoco pasan; el texto normal sí.
        let del = press(
            Code::Backspace,
            IcedKey::Named(Named::Backspace),
            Modifiers::empty(),
            Some("\u{7f}"),
            false,
        );
        assert_eq!(key_input(&del).unwrap().text, None);
        let enter = press(
            Code::Enter,
            IcedKey::Named(Named::Enter),
            Modifiers::empty(),
            Some("\r"),
            false,
        );
        let enter = key_input(&enter).unwrap();
        assert_eq!(enter.text, None);
        assert_eq!(enter.unshifted, None);
        let shifted = press(
            Code::KeyA,
            IcedKey::Character("a".into()),
            Modifiers::SHIFT,
            Some("A"),
            false,
        );
        let shifted = key_input(&shifted).unwrap();
        assert_eq!(shifted.text.as_deref(), Some("A"));
        assert_eq!(shifted.unshifted, Some('a'));
        assert_eq!(shifted.mods, Mods(Mods::SHIFT));
    }

    #[test]
    fn private_use_text_is_dropped() {
        let ev = press(
            Code::ArrowUp,
            IcedKey::Named(Named::ArrowUp),
            Modifiers::empty(),
            Some("\u{F700}"),
            false,
        );
        assert_eq!(key_input(&ev).unwrap().text, None);
        let ev = press(
            Code::F1,
            IcedKey::Named(Named::F1),
            Modifiers::empty(),
            Some("\u{F8FF}"),
            false,
        );
        assert_eq!(key_input(&ev).unwrap().text, None);
        // Fuera del rango de Apple sí pasa.
        let ev = press(
            Code::KeyE,
            IcedKey::Character("e".into()),
            Modifiers::ALT,
            Some("\u{E000}"),
            false,
        );
        assert_eq!(key_input(&ev).unwrap().text.as_deref(), Some("\u{E000}"));
    }

    #[test]
    fn release_and_repeat() {
        let release = Event::KeyReleased {
            key: IcedKey::Character("a".into()),
            modified_key: IcedKey::Character("a".into()),
            physical_key: Physical::Code(Code::KeyA),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
        };
        let k = key_input(&release).unwrap();
        assert_eq!(k.action, KeyAction::Release);
        assert_eq!(k.key, Key::A);
        assert_eq!(k.text, None);
        assert_eq!(k.unshifted, Some('a'));

        let repeat = press(
            Code::KeyA,
            IcedKey::Character("a".into()),
            Modifiers::empty(),
            Some("a"),
            true,
        );
        assert_eq!(key_input(&repeat).unwrap().action, KeyAction::Repeat);

        assert_eq!(key_input(&Event::ModifiersChanged(Modifiers::SHIFT)), None);
    }

    #[test]
    fn logo_is_super_and_mods_combine() {
        let ev = press(
            Code::KeyK,
            IcedKey::Character("k".into()),
            Modifiers::LOGO | Modifiers::ALT | Modifiers::SHIFT | Modifiers::CTRL,
            None,
            false,
        );
        assert_eq!(
            key_input(&ev).unwrap().mods,
            Mods(Mods::SUPER | Mods::ALT | Mods::SHIFT | Mods::CTRL)
        );
    }
}
