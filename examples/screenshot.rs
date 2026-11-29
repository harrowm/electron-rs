//! Boot the Electron, optionally type a line, and write the picture as a PPM
//! file (a debugging aid; the emulator proper writes PNGs).
//!
//!   cargo run --release --example screenshot -- out.ppm [frames] [text to type]
use std::io::Write;
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::keyboard::{find_key, key_for_char};
use electron_rs::machine::ula::display::{HEIGHT, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("output file");
    let frames: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(300);
    let typed = args.next().unwrap_or_default().replace("\\n", "\n");

    let mut e = Electron::new();
    e.load_roms(Path::new("roms")).expect("ROMs in roms/");
    for _ in 0..frames {
        e.run_frame();
    }
    for c in typed.chars() {
        let (key, shift) = key_for_char(c).unwrap_or_else(|| panic!("cannot type {c:?}"));
        let (pos, shift_pos) = (find_key(key).unwrap(), find_key("SHIFT").unwrap());
        e.bus.keyboard.set_key(shift_pos, shift);
        e.bus.keyboard.set_key(pos, true);
        (0..4).for_each(|_| e.run_frame());
        e.bus.keyboard.release_all();
        (0..4).for_each(|_| e.run_frame());
    }
    for _ in 0..60 {
        e.run_frame();
    }
    let rgba = e.bus.ula.display.framebuffer.to_rgba();
    let mut file = std::fs::File::create(&out).unwrap();
    write!(file, "P6\n{WIDTH} {HEIGHT}\n255\n").unwrap();
    for px in rgba.chunks(4) {
        file.write_all(&px[..3]).unwrap();
    }
    println!("wrote {out}: mode {}", e.bus.ula.mode.number());
}
