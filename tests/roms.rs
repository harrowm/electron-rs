//! The ROM images in roms/ are what the README says they are.
mod common;
use std::path::Path;

fn rom(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(common::ROM_DIR).join(name)).expect("ROM present")
}

#[test]
fn os_rom_is_16k_with_vectors_into_the_rom() {
    let os = rom("os100.rom");
    assert_eq!(os.len(), 16384);
    // The reset vector is at FFFC/FFFD = file offset 3FFC/3FFD.
    let reset = u16::from_le_bytes([os[0x3FFC], os[0x3FFD]]);
    assert!(
        reset >= 0xC000,
        "reset vector {reset:04X} should point into the OS ROM"
    );
}

#[test]
fn basic_rom_is_16k_with_a_language_header() {
    let basic = rom("basic2.rom");
    assert_eq!(basic.len(), 16384);
    // A language ROM starts with JMP (4C) or a branch and has the service entry at 8003.
    assert_eq!(
        &basic[9..14],
        b"BASIC",
        "title string follows the ROM header"
    );
}
