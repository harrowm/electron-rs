//! A typist: types text into the Electron's keyboard a key at a time, as if a
//! person were doing it, for `--run` (and `*MENU` after `--archive`).
//!
//! It works in emulated time (ticks), not wall-clock time, so it types at the
//! same pace however fast the emulation is running.

use crate::machine::keyboard::{KeyPos, Keyboard, find_key, key_for_char};
use std::collections::VecDeque;

/// A frame is 20 ms of emulated time.
const TICKS_PER_FRAME: u64 = 40_000;
/// A key stays down for four frames, then up for four.
const HOLD: u64 = 4 * TICKS_PER_FRAME;

/// Turn `\n` and `\\` written as text (as on a command line) into the characters.
pub fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[derive(Default)]
pub struct Typist {
    queue: VecDeque<(KeyPos, bool)>,
    /// When the next key goes down or the current one comes up.
    next_event: u64,
    /// The key held down now, if any.
    down: Option<(KeyPos, bool)>,
}

impl Typist {
    /// Queue `text` to be typed from tick `from` on (RETURN is `\n`). Characters
    /// the keyboard cannot make are skipped.
    pub fn type_text(&mut self, text: &str, from: u64) {
        if self.queue.is_empty() && self.down.is_none() {
            self.next_event = from;
        }
        for c in text.chars() {
            if let Some((key, shift)) = key_for_char(c)
                && let Some(pos) = find_key(key)
            {
                self.queue.push_back((pos, shift));
            }
        }
    }

    /// Is there still something to type?
    pub fn busy(&self) -> bool {
        !self.queue.is_empty() || self.down.is_some()
    }

    /// Press and release keys as time `now` (in ticks) calls for.
    pub fn update(&mut self, now: u64, keyboard: &mut Keyboard) {
        let shift = find_key("SHIFT");
        if let Some((pos, shifted)) = self.down {
            // Hold the key (other code may have cleared the matrix since).
            keyboard.set_key(pos, true);
            if shifted && let Some(shift) = shift {
                keyboard.set_key(shift, true);
            }
            if now >= self.next_event {
                keyboard.set_key(pos, false);
                if shifted && let Some(shift) = shift {
                    keyboard.set_key(shift, false);
                }
                self.down = None;
                self.next_event += HOLD;
            }
        } else if now >= self.next_event
            && let Some((pos, shifted)) = self.queue.pop_front()
        {
            keyboard.set_key(pos, true);
            if shifted && let Some(shift) = shift {
                keyboard.set_key(shift, true);
            }
            self.down = Some((pos, shifted));
            self.next_event = now + HOLD;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_are_turned_into_characters() {
        assert_eq!(unescape("*MENU\\n"), "*MENU\n");
        assert_eq!(unescape("a\\\\b"), "a\\b");
        assert_eq!(unescape("x\\q"), "x\\q", "an unknown escape is kept");
        assert_eq!(unescape("end\\"), "end\\");
    }

    #[test]
    fn keys_go_down_and_up_in_turn_at_the_pace_of_emulated_time() {
        let mut kb = Keyboard::default();
        let mut t = Typist::default();
        t.type_text("A\n", 1000);
        let a = find_key("A").unwrap();
        let ret = find_key("RETURN").unwrap();
        t.update(999, &mut kb);
        assert!(!kb.is_down(a), "not before its time");
        t.update(1000, &mut kb);
        assert!(kb.is_down(a));
        t.update(1000 + HOLD - 1, &mut kb);
        assert!(kb.is_down(a), "held for four frames");
        t.update(1000 + HOLD, &mut kb);
        assert!(!kb.is_down(a));
        assert!(t.busy(), "RETURN is still to come");
        t.update(1000 + HOLD + HOLD - 1, &mut kb);
        assert!(!kb.is_down(ret), "a gap of four frames between keys");
        t.update(1000 + 2 * HOLD, &mut kb);
        assert!(kb.is_down(ret));
        t.update(1000 + 3 * HOLD, &mut kb);
        assert!(!kb.is_down(ret));
        assert!(!t.busy());
    }

    #[test]
    fn shifted_characters_hold_shift_too() {
        let mut kb = Keyboard::default();
        let mut t = Typist::default();
        t.type_text("*", 0);
        t.update(0, &mut kb);
        assert!(kb.is_down(find_key("SHIFT").unwrap()));
        t.update(HOLD, &mut kb);
        assert!(!kb.is_down(find_key("SHIFT").unwrap()));
    }

    #[test]
    fn a_key_cleared_by_other_code_is_pressed_again_while_it_should_be_down() {
        let mut kb = Keyboard::default();
        let mut t = Typist::default();
        t.type_text("A", 0);
        t.update(0, &mut kb);
        kb.release_all(); // the host keyboard update does this every frame
        t.update(10, &mut kb);
        assert!(kb.is_down(find_key("A").unwrap()));
    }

    #[test]
    fn untypable_characters_are_skipped_and_more_text_can_be_added() {
        let mut kb = Keyboard::default();
        let mut t = Typist::default();
        t.type_text("\u{e9}", 0);
        assert!(!t.busy());
        t.type_text("A", 0);
        t.type_text("B", 0);
        t.update(0, &mut kb);
        t.update(HOLD, &mut kb);
        t.update(2 * HOLD, &mut kb);
        assert!(kb.is_down(find_key("B").unwrap()), "both queued, in order");
    }
}
