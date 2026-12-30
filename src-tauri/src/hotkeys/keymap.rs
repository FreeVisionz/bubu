//! Mapping between W3C `KeyboardEvent.code` (physical key), Linux evdev key codes
//! and short display labels. Browsers/WebKit report physical `code` values, which
//! map 1:1 to evdev key codes regardless of keyboard layout.

pub struct KeyDef {
    pub code: &'static str,
    pub evdev: u32,
    pub label: &'static str,
}

pub static KEYS: &[KeyDef] = &[
    KeyDef {
        code: "Escape",
        evdev: 1,
        label: "Esc",
    },
    KeyDef {
        code: "Digit1",
        evdev: 2,
        label: "1",
    },
    KeyDef {
        code: "Digit2",
        evdev: 3,
        label: "2",
    },
    KeyDef {
        code: "Digit3",
        evdev: 4,
        label: "3",
    },
    KeyDef {
        code: "Digit4",
        evdev: 5,
        label: "4",
    },
    KeyDef {
        code: "Digit5",
        evdev: 6,
        label: "5",
    },
    KeyDef {
        code: "Digit6",
        evdev: 7,
        label: "6",
    },
    KeyDef {
        code: "Digit7",
        evdev: 8,
        label: "7",
    },
    KeyDef {
        code: "Digit8",
        evdev: 9,
        label: "8",
    },
    KeyDef {
        code: "Digit9",
        evdev: 10,
        label: "9",
    },
    KeyDef {
        code: "Digit0",
        evdev: 11,
        label: "0",
    },
    KeyDef {
        code: "Minus",
        evdev: 12,
        label: "-",
    },
    KeyDef {
        code: "Equal",
        evdev: 13,
        label: "=",
    },
    KeyDef {
        code: "Backspace",
        evdev: 14,
        label: "Backspace",
    },
    KeyDef {
        code: "Tab",
        evdev: 15,
        label: "Tab",
    },
    KeyDef {
        code: "KeyQ",
        evdev: 16,
        label: "Q",
    },
    KeyDef {
        code: "KeyW",
        evdev: 17,
        label: "W",
    },
    KeyDef {
        code: "KeyE",
        evdev: 18,
        label: "E",
    },
    KeyDef {
        code: "KeyR",
        evdev: 19,
        label: "R",
    },
    KeyDef {
        code: "KeyT",
        evdev: 20,
        label: "T",
    },
    KeyDef {
        code: "KeyY",
        evdev: 21,
        label: "Y",
    },
    KeyDef {
        code: "KeyU",
        evdev: 22,
        label: "U",
    },
    KeyDef {
        code: "KeyI",
        evdev: 23,
        label: "I",
    },
    KeyDef {
        code: "KeyO",
        evdev: 24,
        label: "O",
    },
    KeyDef {
        code: "KeyP",
        evdev: 25,
        label: "P",
    },
    KeyDef {
        code: "BracketLeft",
        evdev: 26,
        label: "[",
    },
    KeyDef {
        code: "BracketRight",
        evdev: 27,
        label: "]",
    },
    KeyDef {
        code: "Enter",
        evdev: 28,
        label: "Enter",
    },
    KeyDef {
        code: "ControlLeft",
        evdev: 29,
        label: "L Ctrl",
    },
    KeyDef {
        code: "KeyA",
        evdev: 30,
        label: "A",
    },
    KeyDef {
        code: "KeyS",
        evdev: 31,
        label: "S",
    },
    KeyDef {
        code: "KeyD",
        evdev: 32,
        label: "D",
    },
    KeyDef {
        code: "KeyF",
        evdev: 33,
        label: "F",
    },
    KeyDef {
        code: "KeyG",
        evdev: 34,
        label: "G",
    },
    KeyDef {
        code: "KeyH",
        evdev: 35,
        label: "H",
    },
    KeyDef {
        code: "KeyJ",
        evdev: 36,
        label: "J",
    },
    KeyDef {
        code: "KeyK",
        evdev: 37,
        label: "K",
    },
    KeyDef {
        code: "KeyL",
        evdev: 38,
        label: "L",
    },
    KeyDef {
        code: "Semicolon",
        evdev: 39,
        label: ";",
    },
    KeyDef {
        code: "Quote",
        evdev: 40,
        label: "'",
    },
    KeyDef {
        code: "Backquote",
        evdev: 41,
        label: "`",
    },
    KeyDef {
        code: "ShiftLeft",
        evdev: 42,
        label: "L Shift",
    },
    KeyDef {
        code: "Backslash",
        evdev: 43,
        label: "\\",
    },
    KeyDef {
        code: "KeyZ",
        evdev: 44,
        label: "Z",
    },
    KeyDef {
        code: "KeyX",
        evdev: 45,
        label: "X",
    },
    KeyDef {
        code: "KeyC",
        evdev: 46,
        label: "C",
    },
    KeyDef {
        code: "KeyV",
        evdev: 47,
        label: "V",
    },
    KeyDef {
        code: "KeyB",
        evdev: 48,
        label: "B",
    },
    KeyDef {
        code: "KeyN",
        evdev: 49,
        label: "N",
    },
    KeyDef {
        code: "KeyM",
        evdev: 50,
        label: "M",
    },
    KeyDef {
        code: "Comma",
        evdev: 51,
        label: ",",
    },
    KeyDef {
        code: "Period",
        evdev: 52,
        label: ".",
    },
    KeyDef {
        code: "Slash",
        evdev: 53,
        label: "/",
    },
    KeyDef {
        code: "ShiftRight",
        evdev: 54,
        label: "R Shift",
    },
    KeyDef {
        code: "NumpadMultiply",
        evdev: 55,
        label: "Num *",
    },
    KeyDef {
        code: "AltLeft",
        evdev: 56,
        label: "L Alt",
    },
    KeyDef {
        code: "Space",
        evdev: 57,
        label: "Space",
    },
    KeyDef {
        code: "CapsLock",
        evdev: 58,
        label: "Caps Lock",
    },
    KeyDef {
        code: "F1",
        evdev: 59,
        label: "F1",
    },
    KeyDef {
        code: "F2",
        evdev: 60,
        label: "F2",
    },
    KeyDef {
        code: "F3",
        evdev: 61,
        label: "F3",
    },
    KeyDef {
        code: "F4",
        evdev: 62,
        label: "F4",
    },
    KeyDef {
        code: "F5",
        evdev: 63,
        label: "F5",
    },
    KeyDef {
        code: "F6",
        evdev: 64,
        label: "F6",
    },
    KeyDef {
        code: "F7",
        evdev: 65,
        label: "F7",
    },
    KeyDef {
        code: "F8",
        evdev: 66,
        label: "F8",
    },
    KeyDef {
        code: "F9",
        evdev: 67,
        label: "F9",
    },
    KeyDef {
        code: "F10",
        evdev: 68,
        label: "F10",
    },
    KeyDef {
        code: "NumLock",
        evdev: 69,
        label: "Num Lock",
    },
    KeyDef {
        code: "ScrollLock",
        evdev: 70,
        label: "Scroll Lock",
    },
    KeyDef {
        code: "Numpad7",
        evdev: 71,
        label: "Num 7",
    },
    KeyDef {
        code: "Numpad8",
        evdev: 72,
        label: "Num 8",
    },
    KeyDef {
        code: "Numpad9",
        evdev: 73,
        label: "Num 9",
    },
    KeyDef {
        code: "NumpadSubtract",
        evdev: 74,
        label: "Num -",
    },
    KeyDef {
        code: "Numpad4",
        evdev: 75,
        label: "Num 4",
    },
    KeyDef {
        code: "Numpad5",
        evdev: 76,
        label: "Num 5",
    },
    KeyDef {
        code: "Numpad6",
        evdev: 77,
        label: "Num 6",
    },
    KeyDef {
        code: "NumpadAdd",
        evdev: 78,
        label: "Num +",
    },
    KeyDef {
        code: "Numpad1",
        evdev: 79,
        label: "Num 1",
    },
    KeyDef {
        code: "Numpad2",
        evdev: 80,
        label: "Num 2",
    },
    KeyDef {
        code: "Numpad3",
        evdev: 81,
        label: "Num 3",
    },
    KeyDef {
        code: "Numpad0",
        evdev: 82,
        label: "Num 0",
    },
    KeyDef {
        code: "NumpadDecimal",
        evdev: 83,
        label: "Num .",
    },
    KeyDef {
        code: "IntlBackslash",
        evdev: 86,
        label: "Intl \\",
    },
    KeyDef {
        code: "F11",
        evdev: 87,
        label: "F11",
    },
    KeyDef {
        code: "F12",
        evdev: 88,
        label: "F12",
    },
    KeyDef {
        code: "NumpadEnter",
        evdev: 96,
        label: "Num Enter",
    },
    KeyDef {
        code: "ControlRight",
        evdev: 97,
        label: "R Ctrl",
    },
    KeyDef {
        code: "NumpadDivide",
        evdev: 98,
        label: "Num /",
    },
    KeyDef {
        code: "PrintScreen",
        evdev: 99,
        label: "PrtSc",
    },
    KeyDef {
        code: "AltRight",
        evdev: 100,
        label: "R Alt",
    },
    KeyDef {
        code: "Home",
        evdev: 102,
        label: "Home",
    },
    KeyDef {
        code: "ArrowUp",
        evdev: 103,
        label: "↑",
    },
    KeyDef {
        code: "PageUp",
        evdev: 104,
        label: "PgUp",
    },
    KeyDef {
        code: "ArrowLeft",
        evdev: 105,
        label: "←",
    },
    KeyDef {
        code: "ArrowRight",
        evdev: 106,
        label: "→",
    },
    KeyDef {
        code: "End",
        evdev: 107,
        label: "End",
    },
    KeyDef {
        code: "ArrowDown",
        evdev: 108,
        label: "↓",
    },
    KeyDef {
        code: "PageDown",
        evdev: 109,
        label: "PgDn",
    },
    KeyDef {
        code: "Insert",
        evdev: 110,
        label: "Ins",
    },
    KeyDef {
        code: "Delete",
        evdev: 111,
        label: "Del",
    },
    KeyDef {
        code: "AudioVolumeMute",
        evdev: 113,
        label: "Mute",
    },
    KeyDef {
        code: "AudioVolumeDown",
        evdev: 114,
        label: "Vol -",
    },
    KeyDef {
        code: "AudioVolumeUp",
        evdev: 115,
        label: "Vol +",
    },
    KeyDef {
        code: "Power",
        evdev: 116,
        label: "Power",
    },
    KeyDef {
        code: "NumpadEqual",
        evdev: 117,
        label: "Num =",
    },
    KeyDef {
        code: "Pause",
        evdev: 119,
        label: "Pause",
    },
    KeyDef {
        code: "NumpadComma",
        evdev: 121,
        label: "Num ,",
    },
    KeyDef {
        code: "MetaLeft",
        evdev: 125,
        label: "L Meta",
    },
    KeyDef {
        code: "MetaRight",
        evdev: 126,
        label: "R Meta",
    },
    KeyDef {
        code: "ContextMenu",
        evdev: 139,
        label: "Menu",
    },
];

pub fn def_for_code(code: &str) -> Option<&'static KeyDef> {
    KEYS.iter().find(|k| k.code == code)
}

pub fn code_to_evdev(code: &str) -> Option<u32> {
    def_for_code(code).map(|k| k.evdev)
}

pub fn label_for(code: &str) -> Option<&'static str> {
    def_for_code(code).map(|k| k.label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_unique_codes_and_keycodes() {
        let mut codes: Vec<&str> = KEYS.iter().map(|k| k.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), KEYS.len(), "duplicate W3C code in keymap");
        let mut evdevs: Vec<u32> = KEYS.iter().map(|k| k.evdev).collect();
        evdevs.sort_unstable();
        evdevs.dedup();
        assert_eq!(evdevs.len(), KEYS.len(), "duplicate evdev code in keymap");
    }

    #[test]
    fn known_keys_roundtrip() {
        assert_eq!(code_to_evdev("F1"), Some(59));
        assert_eq!(code_to_evdev("KeyA"), Some(30));
        assert_eq!(code_to_evdev("Escape"), Some(1));
        assert_eq!(label_for("Space"), Some("Space"));
        assert_eq!(code_to_evdev("KeyDoesNotExist"), None);
    }
}
