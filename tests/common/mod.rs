//! Helpers shared by the integration tests.
#![allow(dead_code)] // each test file uses a different subset

use std::path::{Path, PathBuf};

pub const ROM_DIR: &str = "roms";
pub const TESTDATA_DIR: &str = "testdata";

/// Say a test could not run because some data it needs is missing, and let it
/// pass, so the suite works on a machine without the downloaded test data. On a
/// continuous-integration server set `REQUIRE_TEST_DATA=1`: then a missing file
/// is a failure, so a green result always means the tests ran.
pub fn skipped(reason: impl std::fmt::Display) {
    assert!(
        std::env::var_os("REQUIRE_TEST_DATA").is_none(),
        "test data missing, and REQUIRE_TEST_DATA is set: {reason}"
    );
    eprintln!("SKIPPED: {reason}");
}

/// A file under `testdata/`, or `None` (after calling [`skipped`]) if absent.
pub fn testdata(relative: &str) -> Option<PathBuf> {
    let path = Path::new(TESTDATA_DIR).join(relative);
    if path.exists() {
        Some(path)
    } else {
        skipped(format!(
            "{} (run scripts/fetch_testdata.sh)",
            path.display()
        ));
        None
    }
}

use electron_rs::machine::Electron;
use electron_rs::machine::electron::DiscRoms;
use electron_rs::machine::keyboard::{find_key, key_for_char};

/// An Electron that has booted for `frames` frames (50 a second), or `None`
/// if the ROMs are missing.
pub fn booted_electron(frames: u32) -> Option<Electron> {
    if !Path::new(ROM_DIR).join("os100.rom").exists() {
        skipped(format!("no ROMs in {ROM_DIR}/"));
        return None;
    }
    let mut electron = Electron::new();
    electron.load_roms(Path::new(ROM_DIR)).expect("ROMs load");
    for _ in 0..frames {
        electron.run_frame();
    }
    Some(electron)
}

/// Hold a key down for a few frames, then release it, like a (fast) typist.
pub fn tap(electron: &mut Electron, key: &str, shift: bool) {
    let pos = find_key(key).expect("key exists");
    let shift_pos = find_key("SHIFT").unwrap();
    electron.bus.keyboard.set_key(shift_pos, shift);
    electron.bus.keyboard.set_key(pos, true);
    for _ in 0..4 {
        electron.run_frame();
    }
    electron.bus.keyboard.set_key(pos, false);
    electron.bus.keyboard.set_key(shift_pos, false);
    for _ in 0..4 {
        electron.run_frame();
    }
}

/// Type a line of text (use `\n` for RETURN).
pub fn type_text(electron: &mut Electron, text: &str) {
    for c in text.chars() {
        let (key, shift) = key_for_char(c).unwrap_or_else(|| panic!("cannot type {c:?}"));
        tap(electron, key, shift);
    }
}

/// An Electron with the Plus 1 and/or Plus 3 fitted, booted for `frames`
/// frames; `None` if the ROMs are missing.
pub fn booted_expanded(plus1: bool, plus3: bool, frames: u32) -> Option<Electron> {
    booted_with(plus1, plus3.then(DiscRoms::default), frames)
}

/// As [`booted_expanded`], choosing which disc ROMs the Plus 3 has.
pub fn booted_with(plus1: bool, plus3: Option<DiscRoms>, frames: u32) -> Option<Electron> {
    if !Path::new(ROM_DIR).join("adfs.rom").exists() {
        skipped(format!("no expansion ROMs in {ROM_DIR}/"));
        return None;
    }
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(Path::new(ROM_DIR))
        .expect("ROMs load");
    if plus1 {
        e.fit_plus1(Path::new(ROM_DIR)).expect("Plus 1 ROM");
    }
    if let Some(roms) = plus3 {
        e.fit_plus3(Path::new(ROM_DIR), roms).expect("Plus 3 ROMs");
    }
    e.power_on();
    for _ in 0..frames {
        e.run_frame();
    }
    Some(e)
}

/// Type a line and let the machine work on it for `frames` frames.
pub fn command(e: &mut Electron, line: &str, frames: u32) {
    type_text(e, &format!("{line}\n"));
    for _ in 0..frames {
        e.run_frame();
    }
}
