//! Our frame and interrupt timing against **real Electrons**.
//!
//! `testdata/hardware/` holds the output of hoglet67's `analyze.c` run over
//! logic-analyser captures of a Ferranti-ULA and a Synertek-ULA Electron
//! (hoglet67/ElectronFpga, `timings/`). Each log line `irq at N line L` says
//! the IRQ pin went low N sixteenths of a microsecond (1/8 of one of our
//! ticks) after an arbitrary start. The Electron was running a program that
//! enabled only the RTC and display-end interrupts. The absolute start is
//! arbitrary, so we compare the *gaps* between interrupts, which depend only
//! on the ULA.
mod common;

use electron_rs::machine::ula::video::{DisplayMode, Raster};

/// One interrupt event: time in sixteenths of a microsecond (1/8 tick) and
/// whether it was the RTC (true) or the display end (false).
type Event = (u64, bool);

fn parse_log(text: &str) -> Vec<Event> {
    // The analyser restarts its clock at every frame and prints `frame length:
    // N` (in the same units) at the end of one, so a running total joins the
    // frames up. The first, partial frame has an arbitrary start: skip it.
    let mut events = Vec::new();
    let mut offset = 0u64;
    let mut seen_first_frame = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("frame length: ") {
            let length: u64 = rest.split_whitespace().next().unwrap().parse().unwrap();
            if seen_first_frame {
                offset += length;
            } else {
                seen_first_frame = true;
                events.clear();
            }
        } else if let Some(rest) = line.strip_prefix("irq at ") {
            let (time, line_no) = rest.split_once(" line ").unwrap();
            let line_no: i64 = line_no.trim().parse().unwrap();
            // Lines before the first picture start are -1: start-up noise.
            if line_no >= 0 {
                events.push((offset + time.parse::<u64>().unwrap(), line_no == 99));
            }
        }
    }
    events
}

/// Our model's events for a mode, in the same units, starting from an RTC.
fn model_events(mode: DisplayMode, frames: u32) -> Vec<Event> {
    let mut raster = Raster::default();
    let mut events = Vec::new();
    for tick in 1..=(80_000u64 * frames as u64) {
        let e = raster.advance(mode);
        if e.rtc {
            events.push((tick * 8, true));
        }
        if e.display_end {
            events.push((tick * 8, false));
        }
    }
    events
}

fn gaps(events: &[Event]) -> Vec<i64> {
    events
        .windows(2)
        .map(|p| p[1].0 as i64 - p[0].0 as i64)
        .collect()
}

/// Find where the captured sequence lines up with the model's: the same
/// kinds of event in the same order, and every gap within `tolerance`.
fn assert_matches_model(captured: &[Event], model: &[Event], tolerance: i64) {
    let captured_gaps = gaps(captured);
    let model_gaps = gaps(model);
    // The model repeats every 4 events (one frame: RTC, end, RTC, end).
    let aligned = (0..4).any(|shift| {
        // Kinds must line up too: start the model at an RTC with the right phase.
        captured
            .iter()
            .enumerate()
            .all(|(i, (_, rtc))| *rtc == model[shift + i].1)
            && captured_gaps
                .iter()
                .enumerate()
                .all(|(i, g)| (g - model_gaps[shift + i]).abs() <= tolerance)
    });
    assert!(
        aligned,
        "captured gaps {captured_gaps:?} do not match the model's {:?}",
        &model_gaps[..8]
    );
}

fn check(ula: &str, log: &str, mode: u8) {
    let Some(path) = common::testdata(&format!("hardware/{ula}/{log}.log")) else {
        return;
    };
    let captured = parse_log(&std::fs::read_to_string(path).unwrap());
    assert!(captured.len() >= 8, "a few frames in the log");
    let model = model_events(DisplayMode::from_bits(mode), 20);
    let captured = &captured[..12];
    // 1/8 tick = 1 unit. A tick is 8 units; allow a few units for the
    // capture's sampling and the ULA revisions' differences.
    assert_matches_model(captured, &model, 8);
}

#[test]
fn ferranti_ula_mode_4() {
    check("ferranti_ula", "run_mode4", 4);
}

#[test]
fn ferranti_ula_mode_6() {
    check("ferranti_ula", "run_mode6", 6);
}

#[test]
fn synertek_ula_mode_4() {
    check("synertek_ula", "run_mode4", 4);
}

#[test]
fn synertek_ula_mode_6() {
    check("synertek_ula", "run_mode6", 6);
}

#[test]
fn the_two_ula_revisions_agree_with_each_other() {
    let (Some(a), Some(b)) = (
        common::testdata("hardware/ferranti_ula/run_mode4.log"),
        common::testdata("hardware/synertek_ula/run_mode4.log"),
    ) else {
        return;
    };
    let a = gaps(&parse_log(&std::fs::read_to_string(a).unwrap()));
    let b = gaps(&parse_log(&std::fs::read_to_string(b).unwrap()));
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() <= 4, "{x} vs {y}");
    }
}
