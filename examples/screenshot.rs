//! Boot the Electron, optionally type some lines, and write the picture as a
//! PNG (twice as tall as it is stored: a PAL line is twice a pixel).
//!
//!   cargo run --release --example screenshot -- out.png [--plus3] LINE...
//!
//! Each LINE is typed (use `\n` inside for RETURN); the machine then runs for a
//! couple of seconds so the output has appeared.
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::electron::DiscRoms;
use electron_rs::machine::keyboard::{find_key, key_for_char};
use electron_rs::ui::screenshot::encode_png;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("output file");
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(Path::new("roms"))
        .expect("ROMs in roms/");
    e.fit_plus1(Path::new("roms")).ok();
    let mut lines = Vec::new();
    for arg in args {
        if arg == "--plus3" {
            e.fit_plus3(Path::new("roms"), DiscRoms::default())
                .expect("Plus 3 ROMs");
        } else {
            lines.push(arg);
        }
    }
    e.power_on();
    for _ in 0..300 {
        e.run_frame();
    }
    for line in lines {
        for c in line.replace("\\n", "\n").chars() {
            let (key, shift) = key_for_char(c).unwrap_or_else(|| panic!("cannot type {c:?}"));
            let (pos, shift_pos) = (find_key(key).unwrap(), find_key("SHIFT").unwrap());
            e.bus.keyboard.set_key(shift_pos, shift);
            e.bus.keyboard.set_key(pos, true);
            (0..4).for_each(|_| e.run_frame());
            e.bus.keyboard.release_all();
            (0..4).for_each(|_| e.run_frame());
        }
        (0..200).for_each(|_| e.run_frame());
    }
    let rgba = e.bus.ula.display.framebuffer.to_rgba();
    let doubled: Vec<u8> = rgba
        .chunks(640 * 4)
        .flat_map(|row| [row, row])
        .flatten()
        .copied()
        .collect();
    std::fs::write(&out, encode_png(640, 512, &doubled).unwrap()).unwrap();
    println!("wrote {out} (mode {})", e.bus.ula.mode.number());
}
