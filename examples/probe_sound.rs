//! Run `SOUND 1,-15,PITCH,DURATION` in BASIC and print what the OS writes to
//! the ULA's sound counter (FE06) and mode register (FE07).
//!
//!   cargo run --release --example probe_sound -- 53
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::keyboard::{find_key, key_for_char};

fn main() {
    let pitch = std::env::args().nth(1).unwrap_or_else(|| "53".into());
    let mut e = Electron::new();
    e.load_roms(Path::new("roms")).unwrap();
    for _ in 0..300 {
        e.run_frame();
    }
    let text = format!("SOUND 1,-15,{pitch},100\n");
    let mut last = (e.bus.ula.counter, e.bus.ula.comms);
    let mut seen = Vec::new();
    for c in text.chars() {
        let (key, shift) = key_for_char(c).unwrap();
        let (pos, shift_pos) = (find_key(key).unwrap(), find_key("SHIFT").unwrap());
        e.bus.keyboard.set_key(shift_pos, shift);
        e.bus.keyboard.set_key(pos, true);
        for _ in 0..4 * 40_000 / 1000 {
            e.run_until(e.bus.ticks + 1000);
        }
        e.bus.keyboard.release_all();
        for _ in 0..4 * 40_000 / 1000 {
            e.run_until(e.bus.ticks + 1000);
        }
    }
    for _ in 0..200 * 40 {
        e.run_until(e.bus.ticks + 1000);
        let now = (e.bus.ula.counter, e.bus.ula.comms);
        if now != last {
            seen.push((e.bus.ticks, now.0, format!("{:?}", now.1)));
            last = now;
        }
    }
    for (t, counter, comms) in seen.iter().take(12) {
        println!("tick {t}: FE06 = {counter} ({comms})");
    }
}
