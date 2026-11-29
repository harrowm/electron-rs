//! Mapping host (PC/Mac) keys onto the Electron keyboard.
//!
//! The defaults map by key *position* on a US-style layout, so the key
//! labelled `;` on the host is the Electron's `;` key (and Shift works as on
//! the Electron: Shift+`;` types `+`). The host's Shift, Ctrl and Alt are the
//! Electron's SHIFT, CTRL and FUNC; F12 is BREAK.

use std::collections::BTreeMap;

use eframe::egui::Key;

/// What pressing a host key does on the Electron.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An Electron key, by name (see [`crate::machine::keyboard`]).
    Key(String),
    /// The BREAK key (resets the machine; it is not in the matrix).
    Break,
}

#[derive(Clone, Debug)]
pub struct KeyMap {
    keys: BTreeMap<String, Target>,
}

fn key_name(key: Key) -> String {
    format!("{key:?}")
}

impl Default for KeyMap {
    fn default() -> Self {
        let mut keys = BTreeMap::new();
        let mut bind = |key: Key, target: Target| {
            keys.insert(key_name(key), target);
        };
        let key = |name: &str| Target::Key(name.to_string());
        for (host, name) in [
            (Key::A, "A"),
            (Key::B, "B"),
            (Key::C, "C"),
            (Key::D, "D"),
            (Key::E, "E"),
            (Key::F, "F"),
            (Key::G, "G"),
            (Key::H, "H"),
            (Key::I, "I"),
            (Key::J, "J"),
            (Key::K, "K"),
            (Key::L, "L"),
            (Key::M, "M"),
            (Key::N, "N"),
            (Key::O, "O"),
            (Key::P, "P"),
            (Key::Q, "Q"),
            (Key::R, "R"),
            (Key::S, "S"),
            (Key::T, "T"),
            (Key::U, "U"),
            (Key::V, "V"),
            (Key::W, "W"),
            (Key::X, "X"),
            (Key::Y, "Y"),
            (Key::Z, "Z"),
            (Key::Num0, "0"),
            (Key::Num1, "1"),
            (Key::Num2, "2"),
            (Key::Num3, "3"),
            (Key::Num4, "4"),
            (Key::Num5, "5"),
            (Key::Num6, "6"),
            (Key::Num7, "7"),
            (Key::Num8, "8"),
            (Key::Num9, "9"),
            (Key::Space, "SPACE"),
            (Key::Enter, "RETURN"),
            (Key::Backspace, "DELETE"),
            (Key::Delete, "DELETE"),
            (Key::ArrowLeft, "LEFT"),
            (Key::ArrowRight, "RIGHT"),
            (Key::ArrowUp, "UP"),
            (Key::ArrowDown, "DOWN"),
            (Key::Escape, "ESCAPE"),
            (Key::Minus, "MINUS"),
            (Key::Comma, "COMMA"),
            (Key::Period, "STOP"),
            (Key::Slash, "SLASH"),
            // The host's ; and ' sit where the Electron's ; and : keys are.
            (Key::Semicolon, "SEMICOLON"),
            (Key::Quote, "COLON"),
            (Key::End, "COPY"),
            (Key::Tab, "FUNC"),
        ] {
            bind(host, key(name));
        }
        bind(Key::F12, Target::Break);
        KeyMap { keys }
    }
}

impl KeyMap {
    pub fn get(&self, key: Key) -> Option<&Target> {
        self.keys.get(&key_name(key))
    }

    /// Every host key bound to an Electron key name.
    pub fn host_keys_for(&self, name: &str) -> Vec<&str> {
        self.keys
            .iter()
            .filter(|(_, t)| matches!(t, Target::Key(n) if n == name))
            .map(|(k, _)| k.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::keyboard::find_key;

    #[test]
    fn every_bound_electron_key_exists() {
        let map = KeyMap::default();
        for target in map.keys.values() {
            if let Target::Key(name) = target {
                assert!(find_key(name).is_some(), "{name} is not an Electron key");
            }
        }
    }

    #[test]
    fn every_typeable_character_has_a_host_key() {
        let map = KeyMap::default();
        for name in [
            "A",
            "Z",
            "0",
            "9",
            "SPACE",
            "RETURN",
            "DELETE",
            "MINUS",
            "COLON",
            "SEMICOLON",
            "COMMA",
            "STOP",
            "SLASH",
            "UP",
            "DOWN",
            "LEFT",
            "RIGHT",
            "ESCAPE",
            "COPY",
            "FUNC",
        ] {
            assert!(
                !map.host_keys_for(name).is_empty(),
                "{name} cannot be typed"
            );
        }
    }

    #[test]
    fn positional_mapping_of_punctuation() {
        let map = KeyMap::default();
        assert_eq!(
            map.get(Key::Semicolon),
            Some(&Target::Key("SEMICOLON".into()))
        );
        assert_eq!(map.get(Key::Quote), Some(&Target::Key("COLON".into())));
        assert_eq!(map.get(Key::F12), Some(&Target::Break));
        assert_eq!(map.get(Key::F1), None);
    }
}
