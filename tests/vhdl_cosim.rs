//! Our timing model against **the real ULA design**, cycle for cycle.
//!
//! `tests/golden/ula_clken.script.gz` is a pseudo-random list of CPU bus accesses
//! (ROM reads, RAM reads and writes, I/O, and a write to `FE07` choosing each
//! display mode in turn). `tests/golden/ula_clken.log.gz` is what hoglet67's
//! ElectronULA.vhd did with them in a GHDL simulation: the 16 MHz cycle at
//! which each access completed (when the ULA let the CPU's clock tick).
//! `scripts/gen_ula_traces.sh` regenerates both; running the tests does not
//! need GHDL.
//!
//! This is the Electron's equivalent of the SingleStepTests: an independent
//! oracle for every access the CPU makes, in every display mode.
use std::io::Read;

use electron_rs::machine::timing::{AccessKind, access_cost};
use electron_rs::machine::ula::video::{DisplayMode, Raster};

struct Access {
    addr: u16,
    read: bool,
    data: u8,
}

fn unzip(bytes: &[u8]) -> String {
    let mut text = String::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn script() -> Vec<Access> {
    unzip(include_bytes!("golden/ula_clken.script.gz"))
        .lines()
        .map(|line| {
            let mut parts = line.split_whitespace();
            Access {
                addr: u16::from_str_radix(parts.next().unwrap(), 16).unwrap(),
                read: parts.next().unwrap() == "1",
                data: u8::from_str_radix(parts.next().unwrap(), 16).unwrap(),
            }
        })
        .collect()
}

/// The cycle numbers at which the VHDL completed each access.
fn reference_times() -> Vec<u64> {
    unzip(include_bytes!("golden/ula_clken.log.gz"))
        .lines()
        .map(|line| line.split_whitespace().next().unwrap().parse().unwrap())
        .collect()
}

fn kind(addr: u16) -> AccessKind {
    match addr {
        0x0000..=0x7FFF => AccessKind::Ram,
        0xFC00..=0xFEFF => AccessKind::Io,
        _ => AccessKind::Rom,
    }
}

/// The VHDL's clken pulse is seen one 16 MHz cycle after the tick boundary.
const PULSE_OFFSET: u64 = 1;

/// Ticks the design has run before the first access starts.
const START_TICKS: u64 = 2;

#[test]
fn every_access_completes_when_the_vhdl_says() {
    let accesses = script();
    let reference = reference_times();
    assert_eq!(accesses.len(), reference.len());
    assert!(accesses.len() > 100_000);

    // Until the first FE07 write the design is in mode 0 (all zeros). The
    // testbench holds reset for two 16 MHz cycles and the design's own
    // clock counters have been running from time zero, so the first access
    // starts on the third tick (the first pulse is at cycle 33, not 17).
    let mut mode = DisplayMode::from_bits(0);
    let mut raster = Raster::default();
    let mut tick = 0u64;
    for _ in 0..START_TICKS {
        raster.advance(mode);
        tick += 1;
    }
    let mut mismatches = Vec::new();
    for (i, access) in accesses.iter().enumerate() {
        let start = tick;
        let cost = access_cost(kind(access.addr), start, |at| {
            raster.contended_after(at - start, mode)
        });
        for _ in 0..cost {
            raster.advance(mode);
        }
        tick += cost as u64;
        if !access.read && access.addr & 0xFF0F == 0xFE07 {
            mode = DisplayMode::from_bits(access.data >> 3);
        }
        let expected = tick * 8 + PULSE_OFFSET;
        if expected != reference[i] && mismatches.len() < 10 {
            mismatches.push((i, format!("{:04X}", access.addr), expected, reference[i]));
        }
    }
    assert!(
        mismatches.is_empty(),
        "first mismatches (index, address, ours, VHDL): {mismatches:?}"
    );
}

#[test]
fn the_script_exercises_every_mode_and_every_kind_of_access() {
    let accesses = script();
    let mode_writes: Vec<u8> = accesses
        .iter()
        .filter(|a| !a.read && a.addr == 0xFE07)
        .map(|a| (a.data >> 3) & 7)
        .collect();
    assert_eq!(mode_writes, [0, 1, 2, 3, 4, 5, 6]);
    for wanted in [AccessKind::Rom, AccessKind::Ram, AccessKind::Io] {
        assert!(accesses.iter().any(|a| kind(a.addr) == wanted));
    }
    assert!(accesses.iter().any(|a| !a.read && a.addr < 0x8000));
}
