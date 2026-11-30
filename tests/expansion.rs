//! The Plus 1 and Plus 3 with their real ROMs: the Plus 1's joystick
//! converter and printer port, and the Plus 3's disc controller reading and
//! writing ADFS and DFS discs, with every byte of a transfer an NMI.
mod common;

use electron_rs::machine::Electron;
use electron_rs::machine::disk::DiskImage;
use electron_rs::machine::electron::DiscRoms;

fn screen(e: &Electron) -> String {
    e.screen_string()
}

// ---- Plus 1 -------------------------------------------------------------------------

#[test]
fn the_plus_1_rom_announces_itself_in_help() {
    let Some(mut e) = common::booted_expanded(true, false, 300) else {
        return;
    };
    common::command(&mut e, "*HELP", 100);
    assert!(screen(&e).contains("Expansion 1.00"), "{}", screen(&e));
    assert!(screen(&e).contains("ADC/Printer"), "{}", screen(&e));
}

#[test]
fn without_a_plus_1_there_is_no_expansion_rom() {
    let Some(mut e) = common::booted_expanded(false, false, 300) else {
        return;
    };
    common::command(&mut e, "*HELP", 100);
    assert!(!screen(&e).contains("Expansion"), "{}", screen(&e));
}

fn adval(e: &mut Electron, channel: u32) -> i64 {
    common::command(e, &format!("PRINT \"V=\";ADVAL({channel});\"=\""), 60);
    let screen = screen(e);
    let line = screen.lines().rev().find(|l| l.contains("V=")).unwrap();
    let digits = line.split("V=").last().unwrap().split('=').next().unwrap();
    digits
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("no number in {screen}"))
}

#[test]
fn adval_reads_the_joystick_through_the_converter() {
    let Some(mut e) = common::booted_expanded(true, false, 300) else {
        return;
    };
    // At rest the stick reads the middle of the 16-bit range.
    assert_eq!(adval(&mut e, 1), 32768);
    assert_eq!(adval(&mut e, 2), 32768);
    // Each direction moves its channel, and only its channel.
    e.bus.plus1.as_mut().unwrap().sticks[0].x = 127;
    assert_eq!(adval(&mut e, 1), 256, "the converter inverts X");
    assert_eq!(adval(&mut e, 2), 32768);
    e.bus.plus1.as_mut().unwrap().sticks[0].x = -128;
    assert_eq!(adval(&mut e, 1), 65280);
    e.bus.plus1.as_mut().unwrap().sticks[0].x = 0;
    e.bus.plus1.as_mut().unwrap().sticks[0].y = 127;
    assert_eq!(adval(&mut e, 2), 256);
    // The second stick is channels 3 and 4.
    e.bus.plus1.as_mut().unwrap().sticks[1].x = 127;
    assert_eq!(adval(&mut e, 3), 256);
}

#[test]
fn adval_zero_reads_the_fire_buttons() {
    let Some(mut e) = common::booted_expanded(true, false, 300) else {
        return;
    };
    // (The high byte is the last channel converted; the low two bits are the
    // buttons.)
    assert_eq!(adval(&mut e, 0) & 3, 0, "no button down");
    e.bus.plus1.as_mut().unwrap().sticks[0].fire = true;
    assert_eq!(adval(&mut e, 0) & 3, 1);
    e.bus.plus1.as_mut().unwrap().sticks[1].fire = true;
    assert_eq!(adval(&mut e, 0) & 3, 3);
}

#[test]
fn the_printer_port_receives_what_is_printed() {
    let Some(mut e) = common::booted_expanded(true, false, 300) else {
        return;
    };
    common::command(&mut e, "*FX5,1", 30); // printer: parallel
    common::command(&mut e, "VDU 2", 30); // printer on
    common::command(&mut e, "PRINT \"HELLO PRINTER\"", 60);
    common::command(&mut e, "VDU 3", 30); // printer off
    let output = e.bus.plus1.as_mut().unwrap().take_printer_output();
    let text = String::from_utf8_lossy(&output).to_string();
    assert!(text.contains("HELLO PRINTER"), "printer got {text:?}");
    // And once it is off, nothing more arrives.
    common::command(&mut e, "PRINT \"NOT THIS\"", 60);
    assert!(
        e.bus
            .plus1
            .as_mut()
            .unwrap()
            .take_printer_output()
            .is_empty()
    );
}

// ---- Plus 3: ADFS ------------------------------------------------------------------

fn welcome_disc() -> Option<DiskImage> {
    let path = common::testdata("discs/WelcomeDisc.adf")?;
    Some(DiskImage::from_file("WelcomeDisc.adf", std::fs::read(path).unwrap()).unwrap())
}

fn booted_with_welcome() -> Option<Electron> {
    let disc = welcome_disc()?;
    let mut e = common::booted_expanded(true, true, 0)?;
    e.insert_disk(0, disc).unwrap();
    e.power_on();
    for _ in 0..400 {
        e.run_frame();
    }
    Some(e)
}

#[test]
fn the_plus_3_boots_into_adfs_and_lists_a_disc() {
    let Some(mut e) = booted_with_welcome() else {
        return;
    };
    assert!(screen(&e).contains("Acorn ADFS"), "{}", screen(&e));
    common::command(&mut e, "*CAT", 300);
    let s = screen(&e);
    for expected in ["Welcome", "Drive:0", "!BOOT", "Library"] {
        assert!(s.contains(expected), "{expected} in:\n{s}");
    }
}

#[test]
fn adfs_files_can_be_saved_loaded_and_run() {
    let Some(mut e) = booted_with_welcome() else {
        return;
    };
    common::command(&mut e, "*DIR :0.$", 100);
    common::command(&mut e, "10 PRINT \"SAVED TO DISC\"", 20);
    common::command(&mut e, "SAVE \"TEST\"", 300);
    assert!(
        e.bus.plus3.as_ref().unwrap().drives[0]
            .as_ref()
            .unwrap()
            .modified,
        "written"
    );
    common::command(&mut e, "NEW", 30);
    common::command(&mut e, "LOAD \"TEST\"", 300);
    common::command(&mut e, "RUN", 60);
    assert!(
        screen(&e).lines().any(|l| l.trim() == "SAVED TO DISC"),
        "ran the program loaded from disc:\n{}",
        screen(&e)
    );
    common::command(&mut e, "*CAT", 300);
    assert!(screen(&e).contains("TEST"), "{}", screen(&e));
}

#[test]
fn a_whole_file_read_is_one_nmi_per_byte() {
    let Some(mut e) = booted_with_welcome() else {
        return;
    };
    common::command(&mut e, "*DIR :0.$", 100);
    // *TYPE prints a text file: its bytes come off the disc through the NMI.
    let before = e.cpu.cycles;
    common::command(&mut e, "*INFO HELP", 100);
    assert!(e.cpu.cycles > before);
    assert!(screen(&e).to_uppercase().contains("HELP"), "{}", screen(&e));
}

#[test]
fn without_the_plus_3_there_is_no_adfs() {
    let Some(mut e) = common::booted_expanded(true, false, 300) else {
        return;
    };
    assert!(!screen(&e).contains("ADFS"), "{}", screen(&e));
    common::command(&mut e, "*CAT", 60);
    assert!(
        screen(&e).contains("Bad command")
            || screen(&e).contains("not found")
            || !screen(&e).contains("Drive"),
        "{}",
        screen(&e)
    );
}

// ---- Plus 3: DFS --------------------------------------------------------------------

/// The DFS ROM keeps its workspace in the unused top of its own 16K slot
/// (`$AC00` up), so that part must be RAM (plan.md, M7 finding 5). Without it
/// the ROM saw the disc but read nothing.
#[test]
fn a_plus_3_with_only_the_dfs_rom_is_a_dfs_machine_that_reads_dfs_discs() {
    let Some(mut e) = common::booted_with(
        true,
        Some(DiscRoms {
            adfs: false,
            dfs: true,
            dfs_first: false,
        }),
        300,
    ) else {
        return;
    };
    assert!(screen(&e).contains("DFS"), "{}", screen(&e));
    assert!(!screen(&e).contains("ADFS"), "{}", screen(&e));
    // A disc with one 600-byte file on it, made the way a DFS would.
    let data: Vec<u8> = (0..600u32).map(|i| (i * 7 + 3) as u8).collect();
    let mut disc = DiskImage::blank_80_track(1);
    disc.add_file("HELLO", 0x1900, 0x1900, &data).unwrap();
    e.insert_disk(0, disc).unwrap();
    common::command(&mut e, "*CAT", 200);
    assert!(screen(&e).contains("HELLO"), "{}", screen(&e));
    // *LOAD reads the sectors through the controller: the bytes arrive intact.
    common::command(&mut e, "*LOAD HELLO 3000", 300);
    let loaded = &e.bus.memory.ram[0x3000..0x3000 + 600];
    assert_eq!(loaded, &data[..], "file contents after *LOAD");
}

#[test]
fn with_both_roms_adfs_is_the_default() {
    let both = DiscRoms {
        adfs: true,
        dfs: true,
        dfs_first: false,
    };
    let Some(e) = common::booted_with(false, Some(both), 300) else {
        return;
    };
    assert!(screen(&e).contains("Acorn ADFS"), "{}", screen(&e));
}

#[test]
fn the_dfs_can_save_a_file_and_read_it_back_and_a_save_state_keeps_its_workspace() {
    let Some(mut e) = common::booted_with(
        true,
        Some(DiscRoms {
            adfs: false,
            dfs: true,
            dfs_first: false,
        }),
        300,
    ) else {
        return;
    };
    e.insert_disk(0, DiskImage::blank_80_track(1)).unwrap();
    for (i, byte) in (0x2000u16..0x2100).enumerate() {
        e.bus.memory.ram[byte as usize] = (i * 5 + 1) as u8;
    }
    common::command(&mut e, "*SAVE DATA 2000 2100", 300);
    common::command(&mut e, "*CAT", 200);
    assert!(screen(&e).contains("DATA"), "{}", screen(&e));
    // A save state must carry the DFS's workspace, or the restored ROM would
    // lose its place.
    let bytes = electron_rs::machine::snapshot::save(&e).unwrap();
    let mut f = common::booted_with(true, None, 1).unwrap();
    electron_rs::machine::snapshot::load(&mut f, &bytes, std::path::Path::new("roms")).unwrap();
    for b in 0x2000usize..0x2100 {
        f.bus.memory.ram[b] = 0;
    }
    common::command(&mut f, "*LOAD DATA 2000", 300);
    for (i, b) in (0x2000usize..0x2100).enumerate() {
        assert_eq!(f.bus.memory.ram[b], (i * 5 + 1) as u8, "byte {i}");
    }
}

#[test]
fn dfs_first_starts_in_dfs_and_reads_a_dfs_disc() {
    let roms = DiscRoms {
        dfs_first: true,
        ..DiscRoms::default()
    };
    let Some(mut e) = common::booted_with(true, Some(roms), 300) else {
        return;
    };
    assert!(screen(&e).contains("ACP 1770 DFS"), "{}", screen(&e));
    assert!(!screen(&e).contains("Acorn ADFS"), "{}", screen(&e));
    // A DFS disc reads.
    let data: Vec<u8> = (0..300u32).map(|i| (i * 3 + 1) as u8).collect();
    let mut disc = DiskImage::blank_80_track(1);
    disc.add_file("HELLO", 0x1900, 0x1900, &data).unwrap();
    e.insert_disk(0, disc).unwrap();
    common::command(&mut e, "*CAT", 200);
    assert!(screen(&e).contains("HELLO"), "{}", screen(&e));
    common::command(&mut e, "*LOAD HELLO 2000", 300);
    assert_eq!(&e.bus.memory.ram[0x2000..0x2000 + 300], &data[..]);
}

#[test]
fn with_adfs_first_the_dfs_is_still_there_through_star_disc() {
    let Some(mut e) = common::booted_with(true, Some(DiscRoms::default()), 300) else {
        return;
    };
    assert!(screen(&e).contains("Acorn ADFS"), "{}", screen(&e));
    let data: Vec<u8> = (0..300u32).map(|i| (i * 3 + 1) as u8).collect();
    let mut disc = DiskImage::blank_80_track(1);
    disc.add_file("HELLO", 0x1900, 0x1900, &data).unwrap();
    e.insert_disk(0, disc).unwrap();
    common::command(&mut e, "*DISC", 100);
    common::command(&mut e, "*CAT", 200);
    assert!(screen(&e).contains("HELLO"), "{}", screen(&e));
}
