//! The decisions the main window makes, as plain functions with no window in
//! sight: how many ticks to run, which Electron keys the host keys press.
//! `app.rs` calls these; the tests here check them without opening anything.

use std::collections::HashSet;

use eframe::egui::{Key, Modifiers};

use super::keymap::{KeyMap, Target};
use crate::machine::electron::CLOCK_HZ;
use crate::machine::keyboard::{KeyPos, Keyboard, find_key};

/// If the window stalls, catch up by at most this much real time.
pub const MAX_CATCH_UP_SECONDS: f64 = 0.1;
/// The most ticks run in one go between checks of the clock.
pub const SLICE_TICKS: u64 = 40_000;
/// The fastest the emulation goes (fast tape).
pub const MAX_SPEED: f32 = 100.0;
/// Sound is only played at about normal speed or slower.
const MAX_AUDIBLE_SPEED: f32 = 1.05;

/// Emulated ticks (2 MHz cycles) we are owed but have not run yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TickDebt(f64);

impl TickDebt {
    /// Real time has passed: we now owe the ticks the Electron would have run.
    pub fn owe(&mut self, elapsed_seconds: f64, speed: f32) {
        self.0 += elapsed_seconds.clamp(0.0, MAX_CATCH_UP_SECONDS) * CLOCK_HZ * speed as f64;
    }

    /// The next batch of ticks to run, or `None` once caught up.
    pub fn next_slice(&self) -> Option<u64> {
        (self.0 >= 1.0).then(|| (self.0 as u64).min(SLICE_TICKS))
    }

    /// `executed` ticks have been run (an instruction can overshoot a slice).
    pub fn paid(&mut self, executed: u64) {
        self.0 -= executed as f64;
    }

    /// Forget what is owed (the machine stopped, or we ran out of time).
    pub fn forget(&mut self) {
        self.0 = 0.0;
    }

    /// Out of time: drop a backlog rather than spiral; a fraction of a tick stays.
    pub fn forget_backlog(&mut self) {
        if self.0 >= 1.0 {
            self.0 = 0.0;
        }
    }

    #[cfg(test)]
    pub fn ticks(&self) -> f64 {
        self.0
    }
}

/// The speed we really run at: the slider, unless fast-tape is on and the
/// tape is playing.
pub fn effective_speed(slider: f32, fast_tape: bool, tape_playing: bool) -> f32 {
    if fast_tape && tape_playing {
        MAX_SPEED
    } else {
        slider
    }
}

/// How fast we ran, as a multiple of a real Electron.
pub fn achieved_speed(ticks: u64, seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    ticks as f64 / seconds / CLOCK_HZ
}

/// Should the speaker's samples be played at all?
pub fn sound_is_audible(muted: bool, speed: f32) -> bool {
    !muted && speed <= MAX_AUDIBLE_SPEED
}

/// Speaker samples are 0.0 to 1.0 (the fraction of time the speaker was high);
/// centre them on zero and apply the volume.
pub fn centred_samples(samples: &[f32], volume: f32) -> Vec<f32> {
    let gain = volume * 2.0;
    samples.iter().map(|s| (s - 0.5) * gain).collect()
}

/// The Plus 1 joystick as the arrow keys and Space make it: full deflection
/// either way, and fire.
pub fn stick_from_keys(held: &HashSet<Key>) -> crate::machine::expansion::Stick {
    let axis = |negative: Key, positive: Key| {
        (held.contains(&positive) as i16 - held.contains(&negative) as i16) * 127
    };
    crate::machine::expansion::Stick {
        x: axis(Key::ArrowLeft, Key::ArrowRight),
        // Up is negative on the screen but the stick reads up as positive.
        y: axis(Key::ArrowDown, Key::ArrowUp),
        fire: held.contains(&Key::Space),
    }
}

/// The largest whole number of times the 640x512 picture fits in `available`
/// (width, height), but at least 1.
pub fn integer_scale(available: (f32, f32), picture: (f32, f32)) -> f32 {
    (available.0 / picture.0)
        .min(available.1 / picture.1)
        .floor()
        .max(1.0)
}

/// Set the Electron's keyboard from the host keys held down. Returns whether
/// BREAK (the host's reset key) is held.
pub fn apply_keys(
    keyboard: &mut Keyboard,
    map: &KeyMap,
    held: &HashSet<Key>,
    modifiers: Modifiers,
) -> bool {
    keyboard.release_all();
    let mut press = |pos: Option<KeyPos>| {
        if let Some(pos) = pos {
            keyboard.set_key(pos, true);
        }
    };
    if modifiers.shift {
        press(find_key("SHIFT"));
    }
    if modifiers.ctrl || modifiers.command {
        press(find_key("CTRL"));
    }
    if modifiers.alt {
        press(find_key("FUNC"));
    }
    let mut brk = false;
    for key in held {
        match map.get(*key) {
            Some(Target::Key(name)) => press(find_key(name)),
            Some(Target::Break) => brk = true,
            None => {}
        }
    }
    brk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_owes_ticks_at_the_clock_rate_scaled_by_speed() {
        let mut debt = TickDebt::default();
        debt.owe(0.01, 1.0);
        assert_eq!(debt.ticks(), 20_000.0);
        debt.owe(0.01, 0.5);
        assert_eq!(debt.ticks(), 30_000.0);
    }

    #[test]
    fn a_stalled_window_catches_up_by_at_most_a_tenth_of_a_second() {
        let mut debt = TickDebt::default();
        debt.owe(10.0, 1.0);
        assert_eq!(debt.ticks(), 200_000.0);
        debt.owe(-1.0, 1.0);
        assert_eq!(debt.ticks(), 200_000.0, "time does not run backwards");
    }

    #[test]
    fn slices_are_capped_and_the_debt_is_paid_down() {
        let mut debt = TickDebt::default();
        assert_eq!(debt.next_slice(), None);
        debt.owe(0.05, 1.0); // 100,000 ticks
        assert_eq!(debt.next_slice(), Some(SLICE_TICKS));
        debt.paid(SLICE_TICKS + 3); // an instruction overshoots
        assert_eq!(debt.ticks(), 100_000.0 - 40_003.0);
        debt.forget_backlog();
        assert_eq!(debt.next_slice(), None);
        debt.owe(0.0, 1.0);
        assert_eq!(debt.ticks(), 0.0);
    }

    #[test]
    fn a_fraction_of_a_tick_is_not_a_slice() {
        let mut debt = TickDebt(0.5);
        assert_eq!(debt.next_slice(), None);
        debt.forget_backlog();
        assert_eq!(debt.ticks(), 0.5, "a fraction is kept");
        debt.forget();
        assert_eq!(debt.ticks(), 0.0);
    }

    #[test]
    fn speeds() {
        assert_eq!(effective_speed(1.0, true, true), MAX_SPEED);
        assert_eq!(effective_speed(1.0, true, false), 1.0);
        assert_eq!(effective_speed(2.0, false, true), 2.0);
        assert_eq!(achieved_speed(2_000_000, 1.0), 1.0);
        assert_eq!(achieved_speed(1, 0.0), 0.0);
        assert!(sound_is_audible(false, 1.0));
        assert!(!sound_is_audible(true, 1.0));
        assert!(!sound_is_audible(false, 2.0));
    }

    #[test]
    fn arrow_keys_make_a_joystick() {
        let held = |keys: &[Key]| keys.iter().copied().collect::<HashSet<Key>>();
        let rest = stick_from_keys(&held(&[]));
        assert_eq!((rest.x, rest.y, rest.fire), (0, 0, false));
        let up_right = stick_from_keys(&held(&[Key::ArrowUp, Key::ArrowRight, Key::Space]));
        assert_eq!((up_right.x, up_right.y, up_right.fire), (127, 127, true));
        let down_left = stick_from_keys(&held(&[Key::ArrowDown, Key::ArrowLeft]));
        assert_eq!((down_left.x, down_left.y), (-127, -127));
        let both = stick_from_keys(&held(&[Key::ArrowLeft, Key::ArrowRight]));
        assert_eq!(both.x, 0, "opposite keys cancel");
    }

    #[test]
    fn speaker_samples_are_centred_and_scaled() {
        assert_eq!(centred_samples(&[0.0, 0.5, 1.0], 0.5), [-0.5, 0.0, 0.5]);
        assert!(centred_samples(&[], 1.0).is_empty());
    }

    #[test]
    fn integer_scaling_fits_the_window() {
        let picture = (640.0, 512.0);
        assert_eq!(integer_scale((1300.0, 1100.0), picture), 2.0);
        assert_eq!(integer_scale((1300.0, 1000.0), picture), 1.0);
        assert_eq!(integer_scale((100.0, 100.0), picture), 1.0, "never below 1");
        assert_eq!(integer_scale((1920.0, 1080.0), picture), 2.0);
    }

    #[test]
    fn host_keys_press_electron_keys() {
        let map = KeyMap::default();
        let mut kb = Keyboard::default();
        let held: HashSet<Key> = [Key::A, Key::Space].into_iter().collect();
        let brk = apply_keys(&mut kb, &map, &held, Modifiers::NONE);
        assert!(!brk);
        assert!(kb.is_down(find_key("A").unwrap()));
        assert!(kb.is_down(find_key("SPACE").unwrap()));
        assert!(!kb.is_down(find_key("SHIFT").unwrap()));
        // Modifiers.
        let mods = Modifiers {
            shift: true,
            ctrl: true,
            alt: true,
            ..Modifiers::NONE
        };
        apply_keys(&mut kb, &map, &HashSet::new(), mods);
        for name in ["SHIFT", "CTRL", "FUNC"] {
            assert!(kb.is_down(find_key(name).unwrap()), "{name}");
        }
        assert!(!kb.is_down(find_key("A").unwrap()), "released");
    }

    #[test]
    fn the_break_key_is_reported_not_pressed() {
        let map = KeyMap::default();
        let mut kb = Keyboard::default();
        let held: HashSet<Key> = [Key::F12].into_iter().collect();
        assert!(apply_keys(&mut kb, &map, &held, Modifiers::NONE));
        assert_eq!(kb, Keyboard::default());
    }
}
