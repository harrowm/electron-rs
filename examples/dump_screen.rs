//! Boot the Electron and print the text screen and the raw bytes of cells that
//! are not a known glyph (a debugging aid).
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::screen::wrap_screen_address;

fn main() {
    let frames: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let mut e = Electron::new();
    e.load_roms(Path::new("roms")).expect("ROMs in roms/");
    for _ in 0..frames {
        e.run_frame();
    }
    println!("{}", e.screen_string());
    let mode = e.bus.ula.mode;
    let start = wrap_screen_address(e.bus.ula.screen_start(), mode);
    println!(
        "mode {} start {start:04X} ticks {}",
        mode.number(),
        e.bus.ticks
    );
    for (r, row) in e.screen_text().unwrap().iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            if ch == '?' || ch == '_' {
                let cell = start + (r as u16) * 320 + (c as u16) * 8;
                let bytes: Vec<String> = (0..8)
                    .map(|i| format!("{:02X}", e.bus.memory.ram[(cell + i) as usize]))
                    .collect();
                println!("row {r} col {c}: {ch} @ {cell:04X}: {}", bytes.join(" "));
            }
        }
    }
}
