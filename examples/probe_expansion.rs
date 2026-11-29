//! Boot with the Plus 1 and Plus 3 fitted and type some commands (a debugging aid).
//!   cargo run --release --example probe_expansion -- "*HELP\n" "*CAT\n"
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::disk::DiskImage;
use electron_rs::machine::electron::DiscRoms;
use electron_rs::machine::keyboard::{find_key, key_for_char};

fn main() {
    let mut e = Electron::new();
    e.bus.memory.load_standard_roms(Path::new("roms")).unwrap();
    e.fit_plus1(Path::new("roms")).unwrap();
    e.fit_plus3(Path::new("roms"), DiscRoms::default()).unwrap();
    let bytes = std::fs::read("testdata/discs/WelcomeDisc.adf").unwrap();
    if let Ok(slot) = std::env::var("ADFS_SLOT") {
        let adfs = std::fs::read("roms/adfs.rom").unwrap();
        e.bus.memory.unload_rom(15);
        e.bus.memory.load_rom(slot.parse().unwrap(), &adfs).unwrap();
    }
    e.insert_disk(0, DiskImage::from_file("WelcomeDisc.adf", bytes).unwrap())
        .unwrap();
    e.power_on();
    if let Ok(v) = std::env::var("STICK") {
        let p: Vec<i16> = v.split(',').map(|x| x.parse().unwrap()).collect();
        let s = &mut e.bus.plus1.as_mut().unwrap().sticks[0];
        (s.x, s.y, s.fire) = (p[0], p[1], p.get(2) == Some(&1));
    }
    (0..400).for_each(|_| e.run_frame());
    println!("--- boot\n{}", e.screen_string());
    let printer = |e: &mut Electron| e.bus.plus1.as_mut().unwrap().take_printer_output();
    for line in std::env::args().skip(1) {
        for c in line.replace("\\n", "\n").chars() {
            let (key, shift) = key_for_char(c).unwrap_or_else(|| panic!("cannot type {c:?}"));
            let (pos, sp) = (find_key(key).unwrap(), find_key("SHIFT").unwrap());
            e.bus.keyboard.set_key(sp, shift);
            e.bus.keyboard.set_key(pos, true);
            (0..4).for_each(|_| e.run_frame());
            e.bus.keyboard.release_all();
            (0..4).for_each(|_| e.run_frame());
        }
        (0..300).for_each(|_| e.run_frame());
        println!("--- after {line:?}\n{}", e.screen_string());
    }
    println!(
        "printer got {:?}",
        String::from_utf8_lossy(&printer(&mut e))
    );
}
