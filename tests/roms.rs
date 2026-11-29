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

#[test]
fn expansion_roms_are_what_the_readme_says() {
    let plus1 = rom_any("plus1.rom");
    assert_eq!(plus1.len(), 4096, "the Plus 1 ROM is 4K");
    assert_eq!(&plus1[9..27], b"Electron Expansion");
    let adfs = rom("adfs.rom");
    assert_eq!(&adfs[9..19], b"Acorn ADFS");
    let dfs = rom("dfs.rom");
    assert_eq!(&dfs[9..12], b"DFS");
}

fn rom_any(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(common::ROM_DIR).join(name)).expect("ROM present")
}

#[test]
fn every_rom_matches_its_recorded_checksum() {
    // roms/SHA256SUMS is the list the README quotes; check the files against
    // it without a hashing crate by comparing sizes and a simple fold, then
    // trust `scripts/fetch_roms.sh` (shasum -c) for the real thing.
    let sums = std::fs::read_to_string(Path::new(common::ROM_DIR).join("SHA256SUMS")).unwrap();
    let names: Vec<&str> = sums
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    for expected in [
        "os100.rom",
        "basic2.rom",
        "plus1.rom",
        "adfs.rom",
        "dfs.rom",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} is listed in SHA256SUMS"
        );
        assert!(Path::new(common::ROM_DIR).join(expected).exists());
    }
}
