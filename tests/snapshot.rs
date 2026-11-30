//! Save states: a restored machine behaves exactly like the original.
mod common;

use std::io::{Read, Write};
use std::path::Path;

use electron_rs::machine::Electron;
use electron_rs::machine::snapshot;

fn fresh() -> Electron {
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(Path::new(common::ROM_DIR))
        .unwrap();
    e
}

/// What two identical machines must agree on.
fn state(e: &Electron) -> (Vec<u8>, String, u64, String) {
    (
        e.bus.memory.ram.to_vec(),
        format!("{:?}", e.cpu.regs),
        e.bus.ticks,
        format!(
            "{:?} {:?} {:?}",
            e.bus.ula.raster, e.bus.ula.interrupts, e.bus.ula.mode
        ),
    )
}

#[test]
fn a_restored_machine_runs_identically_to_the_original() {
    let Some(mut original) = common::booted_electron(300) else {
        return;
    };
    common::type_text(&mut original, "10 FOR I=1 TO 5:PRINT I:NEXT\n");
    let bytes = snapshot::save(&original).unwrap();
    // The original carries on...
    common::type_text(&mut original, "RUN\n");
    for _ in 0..100 {
        original.run_frame();
    }
    // ...and a different machine, restored from the file, does the same.
    let mut copy = fresh();
    snapshot::load(&mut copy, &bytes, Path::new(common::ROM_DIR)).unwrap();
    common::type_text(&mut copy, "RUN\n");
    for _ in 0..100 {
        copy.run_frame();
    }
    assert_eq!(
        state(&copy),
        state(&original),
        "same RAM, registers, clock and ULA"
    );
    assert_eq!(copy.screen_string(), original.screen_string());
    assert!(
        copy.screen_string().contains("\n         5\n"),
        "{}",
        copy.screen_string()
    );
}

#[test]
fn the_screen_comes_back_from_the_next_field() {
    let Some(mut original) = common::booted_electron(300) else {
        return;
    };
    let bytes = snapshot::save(&original).unwrap();
    let mut copy = fresh();
    snapshot::load(&mut copy, &bytes, Path::new(common::ROM_DIR)).unwrap();
    // The picture is not saved: after a few fields the restored machine has
    // drawn the same one as the original going on from the same moment.
    for _ in 0..3 {
        original.run_frame();
        copy.run_frame();
    }
    assert!(
        copy.bus.ula.display.framebuffer.pixels == original.bus.ula.display.framebuffer.pixels,
        "the picture is redrawn the same"
    );
    assert!(
        copy.bus
            .ula
            .display
            .framebuffer
            .pixels
            .iter()
            .any(|&p| p != 0),
        "and it is not blank"
    );
}

#[test]
fn snapshots_are_modest_in_size() {
    let Some(e) = common::booted_electron(300) else {
        return;
    };
    let bytes = snapshot::save(&e).unwrap();
    assert!(bytes.len() < 120_000, "{} bytes", bytes.len());
    assert_eq!(&bytes[..2], &[0x1F, 0x8B], "gzip");
}

#[test]
fn expansions_and_discs_are_saved_and_fitted_again() {
    let Some(disc) = common::testdata("discs/WelcomeDisc.adf") else {
        return;
    };
    let Some(mut e) = common::booted_expanded(true, true, 0) else {
        return;
    };
    let image = electron_rs::machine::disk::DiskImage::from_file(
        "WelcomeDisc.adf",
        std::fs::read(disc).unwrap(),
    )
    .unwrap();
    e.insert_disk(0, image).unwrap();
    e.power_on();
    for _ in 0..400 {
        e.run_frame();
    }
    common::command(&mut e, "*DIR :0.$", 100);
    common::command(&mut e, "10 PRINT \"IN A SNAPSHOT\"", 20);
    common::command(&mut e, "SAVE \"SNAP\"", 300);
    e.bus.plus1.as_mut().unwrap().sticks[0].x = 55;
    let bytes = snapshot::save(&e).unwrap();

    // Into a bare Electron: the Plus 1 and Plus 3 appear, with the disc and
    // the file just saved to it.
    let mut copy = fresh();
    assert!(copy.bus.plus3.is_none());
    snapshot::load(&mut copy, &bytes, Path::new(common::ROM_DIR)).unwrap();
    assert!(copy.bus.plus1.is_some() && copy.bus.plus3.is_some());
    assert_eq!(copy.bus.plus1.as_ref().unwrap().sticks[0].x, 55);
    common::command(&mut copy, "*CAT", 300);
    assert!(
        copy.screen_string().contains("SNAP"),
        "{}",
        copy.screen_string()
    );
    common::command(&mut copy, "LOAD \"SNAP\"", 300);
    common::command(&mut copy, "RUN", 60);
    assert!(
        copy.screen_string()
            .lines()
            .any(|l| l.trim() == "IN A SNAPSHOT"),
        "{}",
        copy.screen_string()
    );

    // And the other way: a snapshot of a bare machine takes the expansions away.
    let bare = snapshot::save(&fresh_booted()).unwrap();
    snapshot::load(&mut copy, &bare, Path::new(common::ROM_DIR)).unwrap();
    assert!(copy.bus.plus1.is_none() && copy.bus.plus3.is_none());
    assert!(!copy.bus.memory.has_rom(15) && !copy.bus.memory.has_rom(12));
}

fn fresh_booted() -> Electron {
    let mut e = fresh();
    e.power_on();
    e
}

#[test]
fn a_bad_file_or_a_missing_rom_leaves_the_machine_as_it_was() {
    let Some(mut e) = common::booted_electron(100) else {
        return;
    };
    let before = state(&e);
    let dir = Path::new(common::ROM_DIR);
    assert!(snapshot::load(&mut e, b"not gzip at all", dir).is_err());
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(b"{\"version\": 1}").unwrap();
    assert!(
        snapshot::load(&mut e, &gz.finish().unwrap(), dir)
            .unwrap_err()
            .contains("not a save state")
    );
    // A newer version is refused clearly.
    let good = snapshot::save(&e).unwrap();
    let mut json = String::new();
    flate2::read::GzDecoder::new(&good[..])
        .read_to_string(&mut json)
        .unwrap();
    let newer = json.replacen("\"version\":1", "\"version\":99", 1);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(newer.as_bytes()).unwrap();
    let error = snapshot::load(&mut e, &gz.finish().unwrap(), dir).unwrap_err();
    assert!(error.contains("version 99"), "{error}");
    // A snapshot that needs the Plus 1 ROM, loaded where it is not.
    let mut with_plus1 = fresh();
    if with_plus1.fit_plus1(dir).is_ok() {
        with_plus1.power_on();
        let saved = snapshot::save(&with_plus1).unwrap();
        let empty = std::env::temp_dir().join(format!("electron-rs-norom-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        let error = snapshot::load(&mut e, &saved, &empty).unwrap_err();
        assert!(error.contains("plus1.rom"), "{error}");
        std::fs::remove_dir_all(empty).ok();
    }
    assert_eq!(state(&e), before, "nothing changed");
}

#[test]
fn a_machine_that_starts_in_dfs_is_restored_in_dfs_with_its_workspace() {
    use electron_rs::machine::electron::DiscRoms;
    let roms = DiscRoms {
        dfs_first: true,
        ..DiscRoms::default()
    };
    let Some(original) = common::booted_with(true, Some(roms), 300) else {
        return;
    };
    let bytes = snapshot::save(&original).unwrap();
    let Some(mut copy) = common::booted_expanded(true, false, 1) else {
        return;
    };
    snapshot::load(&mut copy, &bytes, Path::new(common::ROM_DIR)).unwrap();
    assert!(copy.memory_has_rom_for_tests(2), "ADFS below the DFS");
    assert!(!copy.memory_has_rom_for_tests(15));
    assert!(copy.memory_has_rom_for_tests(3));
    for addr in 0xB500..0xB800u16 {
        assert_eq!(
            copy.bus.peek(addr),
            original.bus.peek(addr),
            "DFS workspace at {addr:04X}"
        );
    }
}
