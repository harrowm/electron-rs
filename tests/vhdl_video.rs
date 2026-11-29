//! Our picture against **the real ULA design**, scanline by scanline.
//!
//! `tests/golden/ula_video.script.gz` sets the ULA up in each display mode
//! (and with awkward screen start addresses), with a random palette, over RAM
//! holding a known pattern, and lets it draw. `ula_video.log.gz` holds, for
//! every scanline of the simulation of hoglet67's ElectronULA.vhd, a hash of
//! its red, green and blue outputs. We run the same script through our model
//! and hash our pixels the same way. Only lines where nothing was changing are
//! compared (from the second field after the last register write to the first
//! write of the next set-up), since exactly when a mid-line change lands is a
//! separate question. `scripts/gen_ula_traces.sh` regenerates the files.
use std::io::Read;

use electron_rs::machine::timing::{AccessKind, access_cost};
use electron_rs::machine::ula::Ula;
use electron_rs::machine::ula::display::{HEIGHT, WIDTH};
use electron_rs::machine::ula::video::DisplayMode;

/// The RAM pattern the VHDL is initialised with.
fn ram_pattern() -> Vec<u8> {
    (0..0x8000usize)
        .map(|i| ((i * 167 + (i / 256) * 91 + 13) % 256) as u8)
        .collect()
}

fn unzip(bytes: &[u8]) -> String {
    let mut text = String::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_string(&mut text)
        .unwrap();
    text
}

/// The VHDL's pixel output lags the beam by this many 16 MHz clocks (found by
/// trying 0 to 16: only 2 matches every line).
const LATENCY: usize = 2;

/// The hash the testbench computes over a line of 1024 clocks.
fn hash_line(clocks: impl Iterator<Item = u8>) -> u32 {
    clocks.fold(0u32, |acc, v| (acc * 31 + v as u32) % 1_000_003)
}

struct Run {
    /// Hash of each scanline since the start.
    hashes: Vec<u32>,
    /// Absolute line numbers at which a field began.
    field_starts: Vec<usize>,
    /// For each set-up: (line at which its first write began, line at which
    /// its last write finished).
    setups: Vec<(usize, usize)>,
    /// How many different colours each set-up's finished picture had.
    colours: Vec<usize>,
}

fn run_script() -> Run {
    let script = unzip(include_bytes!("golden/ula_video.script.gz"));
    let ram = ram_pattern();
    let mut ula = Ula::power_on();
    ula.mode = DisplayMode::from_bits(0);
    let mut run = Run {
        hashes: Vec::new(),
        field_starts: Vec::new(),
        setups: Vec::new(),
        colours: Vec::new(),
    };
    let mut ticks = 0u64;

    let tick = |ula: &mut Ula, run: &mut Run, ticks: &mut u64| {
        let at = ula.raster;
        let events = ula.tick(&ram);
        *ticks += 1;
        if at.tick == 127 {
            let blank = at.line as usize >= HEIGHT;
            let row = &ula.display.framebuffer.pixels[(at.line as usize).min(HEIGHT - 1) * WIDTH..]
                [..WIDTH];
            let shifted = (0..1024).map(|clock| {
                if blank || clock < LATENCY || clock - LATENCY >= WIDTH {
                    0
                } else {
                    row[clock - LATENCY]
                }
            });
            run.hashes.push(hash_line(shifted));
        }
        if events.new_field {
            run.field_starts.push(run.hashes.len());
        }
    };

    // The design has run for two ticks before the first access (see vhdl_cosim.rs).
    for _ in 0..2 {
        tick(&mut ula, &mut run, &mut ticks);
    }
    for line in script.lines() {
        if let Some(n) = line.strip_prefix("W ") {
            for _ in 0..n.parse::<u32>().unwrap() {
                tick(&mut ula, &mut run, &mut ticks); // a ROM read: one tick
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        let addr = u16::from_str_radix(parts.next().unwrap(), 16).unwrap();
        let read = parts.next().unwrap() == "1";
        let data = u8::from_str_radix(parts.next().unwrap(), 16).unwrap();
        assert!(
            !read && (0xFE00..0xFF00).contains(&addr),
            "scripts only write ULA registers"
        );
        if addr == 0xFE07 {
            if !run.setups.is_empty() {
                run.colours.push(distinct_colours(&ula));
            }
            run.setups.push((run.hashes.len(), 0));
        }
        let start = ticks;
        let (raster, mode) = (ula.raster, ula.mode);
        let cost = access_cost(AccessKind::Io, start, |at| {
            raster.contended_after(at - start, mode)
        });
        for _ in 0..cost {
            tick(&mut ula, &mut run, &mut ticks);
        }
        ula.write(addr, data);
        run.setups.last_mut().unwrap().1 = run.hashes.len();
    }
    run.colours.push(distinct_colours(&ula));
    run
}

fn distinct_colours(ula: &Ula) -> usize {
    let mut seen = [false; 8];
    for &pixel in &ula.display.framebuffer.pixels {
        seen[pixel as usize & 7] = true;
    }
    seen.iter().filter(|&&s| s).count()
}

#[test]
fn the_picture_matches_the_vhdl_line_by_line() {
    let run = run_script();
    let reference: Vec<u32> = unzip(include_bytes!("golden/ula_video.log.gz"))
        .lines()
        .map(|line| line.split_whitespace().nth(1).unwrap().parse().unwrap())
        .collect();
    assert!(
        reference.len() > run.hashes.len() - 2,
        "the VHDL ran as long as we did"
    );

    let mut compared = 0;
    let mut wrong = Vec::new();
    for (i, &(first_write, last_write)) in run.setups.iter().enumerate() {
        // From the second field start after the last write, so the new screen
        // start has been latched and any partly-drawn field is over.
        let latched = run
            .field_starts
            .iter()
            .copied()
            .find(|&f| f > last_write)
            .unwrap();
        let from = latched + 2;
        let to = run
            .setups
            .get(i + 1)
            .map_or(run.hashes.len(), |next| next.0)
            - 2;
        let _ = first_write;
        for line in from..to {
            compared += 1;
            if run.hashes[line] != reference[line] && wrong.len() < 12 {
                wrong.push((i, line));
            }
        }
    }
    assert!(compared > 16 * 400, "{compared} lines compared");
    // A picture of one colour would match whatever address it was read from.
    for (i, &colours) in run.colours.iter().enumerate() {
        assert!(
            colours >= 2,
            "set-up {i}: the picture has {colours} colour(s)"
        );
    }
    assert!(
        wrong.is_empty(),
        "set-up and line of the first differences: {wrong:?}"
    );
}

#[test]
fn the_script_covers_every_mode_and_a_range_of_start_addresses() {
    let script = unzip(include_bytes!("golden/ula_video.script.gz"));
    let modes: Vec<u8> = script
        .lines()
        .filter(|l| l.starts_with("FE07"))
        .map(|l| (u8::from_str_radix(&l[7..], 16).unwrap() >> 3) & 7)
        .collect();
    for mode in 0..=7 {
        assert!(modes.contains(&mode), "mode {mode}");
    }
    assert_eq!(modes.len(), 16);
}
