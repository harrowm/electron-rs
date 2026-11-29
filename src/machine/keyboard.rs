//! The keyboard: 14 lines of 4 keys, read through the *address bus*.
//!
//! There is no keyboard port. While ROM slot 8 or 9 is paged in, a read from
//! `8000-BFFF` returns, in the low four bits, the keys pressed on every
//! keyboard line whose address bit (A0 to A13) is 0 in the address read; the
//! OS clears one bit to scan one line, or none to ask "any key at all?". The
//! high four bits read as 0.

use serde::{Deserialize, Serialize};

/// Names of the keys, by line then bit (bit 0 first). `""` means no key.
const KEYS: [[&str; 4]; 14] = [
    ["RIGHT", "COPY", "", "SPACE"],
    ["LEFT", "DOWN", "RETURN", "DELETE"],
    ["MINUS", "UP", "COLON", ""],
    ["0", "P", "SEMICOLON", "SLASH"],
    ["9", "O", "L", "STOP"],
    ["8", "I", "K", "COMMA"],
    ["7", "U", "J", "M"],
    ["6", "Y", "H", "N"],
    ["5", "T", "G", "B"],
    ["4", "R", "F", "V"],
    ["3", "E", "D", "C"],
    ["2", "W", "S", "X"],
    ["1", "Q", "A", "Z"],
    ["ESCAPE", "FUNC", "CTRL", "SHIFT"],
];

/// Where a key is: its line (0 to 13) and bit (0 to 3).
pub type KeyPos = (usize, usize);

/// Find a key by name (see the table above; also `CAPS` is not a key here).
pub fn find_key(name: &str) -> Option<KeyPos> {
    if name.is_empty() {
        return None;
    }
    for (line, row) in KEYS.iter().enumerate() {
        if let Some(bit) = row.iter().position(|&k| k == name) {
            return Some((line, bit));
        }
    }
    None
}

/// The key and whether SHIFT is needed to type an ASCII character.
pub fn key_for_char(c: char) -> Option<(&'static str, bool)> {
    let shifted = |name| Some((name, true));
    let plain = |name| Some((name, false));
    match c {
        'A'..='Z' => {
            let i = c as usize - 'A' as usize;
            plain(
                [
                    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
                    "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
                ][i],
            )
        }
        '0'..='9' => {
            plain(["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][c as usize - '0' as usize])
        }
        ' ' => plain("SPACE"),
        '\n' => plain("RETURN"),
        ',' => plain("COMMA"),
        '.' => plain("STOP"),
        '/' => plain("SLASH"),
        ';' => plain("SEMICOLON"),
        ':' => plain("COLON"),
        '-' => plain("MINUS"),
        '!' => shifted("1"),
        '"' => shifted("2"),
        '#' => shifted("3"),
        '$' => shifted("4"),
        '%' => shifted("5"),
        '&' => shifted("6"),
        '\'' => shifted("7"),
        '(' => shifted("8"),
        ')' => shifted("9"),
        '=' => shifted("MINUS"),
        '*' => shifted("COLON"),
        '+' => shifted("SEMICOLON"),
        '<' => shifted("COMMA"),
        '>' => shifted("STOP"),
        '?' => shifted("SLASH"),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyboard {
    /// For each line, a mask of the keys held (bit n = key n of the line).
    lines: [u8; 14],
}

impl Keyboard {
    pub fn set_key(&mut self, (line, bit): KeyPos, down: bool) {
        if down {
            self.lines[line] |= 1 << bit;
        } else {
            self.lines[line] &= !(1 << bit);
        }
    }

    pub fn is_down(&self, (line, bit): KeyPos) -> bool {
        self.lines[line] & (1 << bit) != 0
    }

    pub fn release_all(&mut self) {
        self.lines = [0; 14];
    }

    /// What a read at `addr` returns while the keyboard is paged in: the OR
    /// of every line whose address bit is 0.
    pub fn read(&self, addr: u16) -> u8 {
        (0..14)
            .filter(|line| addr & (1 << line) == 0)
            .fold(0, |keys, line| keys | self.lines[line])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_keys_reads_zero() {
        let k = Keyboard::default();
        assert_eq!(k.read(0x8000), 0);
        assert_eq!(k.read(0xBFFF), 0);
    }

    #[test]
    fn a_key_appears_only_when_its_line_bit_is_low() {
        let mut k = Keyboard::default();
        k.set_key(find_key("A").unwrap(), true); // line 12, bit 2
        assert_eq!(k.read(0x8000 | !(1 << 12) & 0x3FFF), 0x04);
        assert_eq!(
            k.read(0x8000 | (1 << 12)),
            0,
            "line 12's bit high: not selected"
        );
        assert_eq!(k.read(0xBFFF), 0, "all bits high: nothing selected");
        assert_eq!(k.read(0x8000), 0x04, "all low: every line is selected");
    }

    #[test]
    fn several_selected_lines_are_ored_together() {
        let mut k = Keyboard::default();
        k.set_key(find_key("A").unwrap(), true); // line 12, bit 2
        k.set_key(find_key("SPACE").unwrap(), true); // line 0, bit 3
        let both_selected = 0x8000 | (0x3FFF & !(1 << 12) & !1);
        assert_eq!(k.read(both_selected), 0x04 | 0x08);
        let only_space = 0x8000 | (0x3FFF & !1);
        assert_eq!(k.read(only_space), 0x08);
    }

    #[test]
    fn the_matrix_matches_the_documented_layout() {
        let positions = [
            ("RIGHT", (0, 0)),
            ("COPY", (0, 1)),
            ("SPACE", (0, 3)),
            ("LEFT", (1, 0)),
            ("RETURN", (1, 2)),
            ("DELETE", (1, 3)),
            ("MINUS", (2, 0)),
            ("UP", (2, 1)),
            ("COLON", (2, 2)),
            ("0", (3, 0)),
            ("P", (3, 1)),
            ("SEMICOLON", (3, 2)),
            ("SLASH", (3, 3)),
            ("STOP", (4, 3)),
            ("COMMA", (5, 3)),
            ("1", (12, 0)),
            ("Z", (12, 3)),
            ("ESCAPE", (13, 0)),
            ("FUNC", (13, 1)),
            ("CTRL", (13, 2)),
            ("SHIFT", (13, 3)),
        ];
        for (name, pos) in positions {
            assert_eq!(find_key(name), Some(pos), "{name}");
        }
        assert_eq!(find_key("NOPE"), None);
        assert_eq!(find_key(""), None);
    }

    #[test]
    fn every_key_name_is_unique() {
        let mut seen = std::collections::HashSet::new();
        for row in KEYS {
            for name in row.iter().filter(|n| !n.is_empty()) {
                assert!(seen.insert(*name), "{name} twice");
            }
        }
        assert_eq!(seen.len(), 14 * 4 - 2, "two matrix positions have no key");
    }

    #[test]
    fn typing_characters() {
        assert_eq!(key_for_char('A'), Some(("A", false)));
        assert_eq!(key_for_char('"'), Some(("2", true)));
        assert_eq!(key_for_char('*'), Some(("COLON", true)));
        assert_eq!(key_for_char('\n'), Some(("RETURN", false)));
        assert_eq!(key_for_char('~'), None);
        // Every character we can type maps to a real key.
        for c in (' '..='Z').chain(std::iter::once('\n')) {
            if let Some((name, _)) = key_for_char(c) {
                assert!(find_key(name).is_some(), "{c:?} -> {name}");
            }
        }
    }

    #[test]
    fn release_all() {
        let mut k = Keyboard::default();
        k.set_key((3, 1), true);
        assert!(k.is_down((3, 1)));
        k.release_all();
        assert!(!k.is_down((3, 1)));
        assert_eq!(k.read(0x8000), 0);
    }
}
