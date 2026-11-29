//! How fast does the emulator run? Boots the Electron and runs BASIC for a
//! while, reporting the speed as a multiple of a real Electron.
//!
//!   cargo run --release --example bench
use std::path::Path;
use std::time::Instant;

use electron_rs::machine::Electron;
use electron_rs::machine::electron::CLOCK_HZ;

fn main() {
    let mut e = Electron::new();
    e.load_roms(Path::new("roms")).expect("ROMs in roms/");
    for mode in [6u8, 0] {
        // Settle at the prompt, then put the display in the mode (the ULA
        // register directly) so the screen contention differs.
        for _ in 0..200 {
            e.run_frame();
        }
        e.bus.ula.write(0xFE07, (mode << 3) | 2);
        let mut best = f64::MAX;
        for _ in 0..3 {
            let start_ticks = e.bus.ticks;
            let start = Instant::now();
            for _ in 0..500 {
                e.run_frame();
            }
            let seconds = start.elapsed().as_secs_f64();
            let _ = start_ticks;
            best = best.min(seconds);
        }
        let ticks = 500.0 * 40_000.0;
        println!("mode {mode}: {:.0}x real time", ticks / best / CLOCK_HZ);
    }
}
