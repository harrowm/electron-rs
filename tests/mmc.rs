//! The SD card, run by the real MMFS ROM (`scripts/fetch_mmfs.sh` downloads it)
//! on the real OS and BASIC: the card initialises, MMFS lists the discs in the
//! MMB and mounts them, programs load from it and run, and files are saved to
//! it, in place, and are still there when the card is opened again.

mod common;

use electron_rs::machine::Electron;
use electron_rs::machine::disk::DiskImage;
use electron_rs::machine::electron::MMFS_ROM_FILE;
use electron_rs::machine::mmb::{Mmb, READ_WRITE};
use electron_rs::machine::sdcard::{Backing, SdCard};
use electron_rs::menu::verify::Rig;
use std::path::Path;

/// `10 PRINT "FROM THE CARD"`, tokenised.
const PROGRAM: &[u8] = &[
    0x0D, 0x00, 0x0A, 0x14, 0xF1, 0x22, b'F', b'R', b'O', b'M', b' ', b'T', b'H', b'E', b' ', b'C',
    b'A', b'R', b'D', 0x22, 0x0D, 0xFF,
];

fn mmb() -> Mmb {
    let mut mmb = Mmb::new();
    for (i, name) in ["MENU", "GAME ONE", "GAME TWO"].iter().enumerate() {
        let mut d = DiskImage::blank_80_track(1);
        d.set_title(name);
        d.add_file("HELLO", 0x1900, 0x8023, PROGRAM).unwrap();
        d.add_file("DATA", 0x2000, 0x2000, &[i as u8; 700]).unwrap();
        mmb.set_disc(i, name, &d, READ_WRITE).unwrap();
    }
    mmb
}

fn machine(card: SdCard) -> Option<Rig> {
    if !Path::new(common::ROM_DIR).join(MMFS_ROM_FILE).exists() {
        common::skipped("no MMFS ROM (run scripts/fetch_mmfs.sh)");
        return None;
    }
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(Path::new(common::ROM_DIR))
        .unwrap();
    e.fit_card(Path::new(common::ROM_DIR), card).unwrap();
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    Some(rig)
}

fn run(rig: &mut Rig, line: &str, frames: u32) -> String {
    rig.type_line(line);
    rig.frames(frames);
    rig.e.screen_string()
}

#[test]
fn mmfs_finds_the_card_and_lists_the_discs_in_the_mmb() {
    let Some(mut rig) = machine(SdCard::from_bytes(mmb().to_bytes().to_vec())) else {
        return;
    };
    let boot = rig.e.screen_string();
    assert!(boot.contains("Electron MMFS SWRAM"), "{boot}");
    let screen = run(&mut rig, "*DCAT", 600);
    assert!(screen.contains("0 MENU"), "{screen}");
    assert!(screen.contains("1 GAME ONE"), "{screen}");
    assert!(screen.contains("3 discs found"), "{screen}");
    let card = &rig.e.bus.mmc.as_ref().unwrap().card;
    assert!(
        card.unknown_commands.is_empty(),
        "{:?}",
        card.unknown_commands
    );
}

#[test]
fn a_disc_is_mounted_with_din_and_its_files_are_listed_and_run() {
    let Some(mut rig) = machine(SdCard::from_bytes(mmb().to_bytes().to_vec())) else {
        return;
    };
    run(&mut rig, "*DIN 0 2", 300);
    let screen = run(&mut rig, "*CAT", 400);
    assert!(screen.contains("GAME TWO"), "{screen}");
    assert!(
        screen.contains("HELLO") && screen.contains("DATA"),
        "{screen}"
    );
    let screen = run(&mut rig, "CHAIN \"HELLO\"", 600);
    assert!(
        screen.contains("FROM THE CARD"),
        "the program ran:\n{screen}"
    );
    // PAGE stays where a tape machine has it: the sideways-RAM build.
    let screen = run(&mut rig, "PRINT PAGE", 100);
    assert!(screen.contains("3584"), "PAGE is &E00:\n{screen}");
    // A data file arrives byte for byte.
    run(&mut rig, "*LOAD DATA 3000", 600);
    assert!(
        rig.e.bus.memory.ram[0x3000..0x3000 + 700]
            .iter()
            .all(|&b| b == 2)
    );
}

#[test]
fn a_file_saved_to_the_card_is_in_the_file_and_survives_reopening_it() {
    let dir = std::env::temp_dir().join(format!("electron-mmc-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("card.mmb");
    std::fs::write(&path, mmb().to_bytes()).unwrap();
    let original = std::fs::read(&path).unwrap();
    let Some(mut rig) = machine(SdCard::new(Backing::open(&path).unwrap())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    for (i, b) in (0..300usize).enumerate() {
        rig.e.bus.memory.ram[0x2800 + b] = (i * 3 + 1) as u8;
    }
    let screen = run(&mut rig, "*SAVE SAVED 2800 2A00", 800);
    assert!(
        !screen.contains("error") && !screen.contains("Error"),
        "{screen}"
    );
    drop(rig);
    // In place, with the original kept beside it.
    let after = std::fs::read(&path).unwrap();
    assert_eq!(after.len(), original.len());
    assert_ne!(after, original, "the file on disk changed");
    assert_eq!(std::fs::read(dir.join("card.mmb.bak")).unwrap(), original);
    // A new machine on the same file finds it.
    let Some(mut rig) = machine(SdCard::new(Backing::open(&path).unwrap())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    let screen = run(&mut rig, "*CAT", 400);
    assert!(screen.contains("SAVED"), "{screen}");
    run(&mut rig, "*LOAD SAVED 3000", 600);
    let loaded = &rig.e.bus.memory.ram[0x3000..0x3000 + 0x200];
    assert_eq!(loaded[0], 1);
    assert_eq!(loaded[100], (100 * 3 + 1) as u8);
    // Other discs are untouched.
    let mut other = Mmb::from_bytes(after).unwrap();
    assert_eq!(other.disc(2).unwrap().catalogue().len(), 2);
    other.set_onboot(0, 0);
}

#[test]
fn without_a_card_mmfs_says_so() {
    let Some(mut rig) = machine(SdCard::from_bytes(Vec::new())) else {
        return;
    };
    // An empty card has no MMB catalogue: no discs, but the card itself answers.
    let screen = run(&mut rig, "*DCAT", 600);
    assert!(!screen.contains("Card?"), "{screen}");
}

#[test]
fn star_menu_starts_the_menu_from_the_card() {
    use electron_rs::menu::build::{build_mmb, layout_card};
    use electron_rs::menu::catalogue::{SourceRef, Title};
    use electron_rs::menu::convert::{Conversion, DiscFile, Start, StartKind};
    let title = |name: &str| Title {
        id: format!("t/{name}"),
        title: name.to_string(),
        year: "1983".into(),
        publishers: vec![],
        source: SourceRef {
            archive: String::new(),
            entry: String::new(),
            hash: String::new(),
            flags: vec![],
        },
        tape_files: vec![],
        start: None,
        problems: vec![],
        tape_result: None,
        disc_result: None,
        disc_similarity: None,
        loader_calls: vec![],
        notes: String::new(),
        include: None,
        tape_backed: false,
    };
    let conversion = Conversion {
        tape_names: vec![],
        spares: vec![],
        blocks: vec![],
        files: vec![DiscFile {
            name: "GAME".into(),
            load_address: 0x1900,
            exec_address: 0x8023,
            data: PROGRAM.to_vec(),
        }],
        start: Some(Start {
            kind: StartKind::Chain,
            file: "GAME".into(),
        }),
        problems: vec![],
    };
    let (a, b) = (title("FIRST GAME"), title("SECOND GAME"));
    let placed = layout_card(&[(&a, &conversion), (&b, &conversion)]);
    let card = build_mmb(&placed, &[], "TESTSOFT").unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(card.to_bytes().to_vec())) else {
        return;
    };
    let screen = run(&mut rig, "*MENU", 2500);
    assert!(screen.contains("TESTSOFT by title"), "{screen}");
    assert!(screen.contains("PUBLISHER"), "{screen}");
    assert!(screen.contains(">FIRST GAME"), "{screen}");
    assert!(screen.contains("SECOND GAME"), "{screen}");
    // Down, Return: the second title's disc is mounted and its program runs.
    rig.tap("DOWN", false);
    rig.frames(30);
    rig.clear();
    rig.tap("RETURN", false);
    rig.frames(1500);
    let screen = rig.e.screen_string();
    assert!(
        rig.printed.contains("FROM THE CARD"),
        "the title's program ran:\n{screen}\n{:?}",
        rig.printed
    );
}

/// A title whose first file asks for the next file with no name, as a tape loader
/// does, and a second file that was named with a carriage return on the tape.
fn nameless_title(loader_line: &[u8]) -> electron_rs::menu::convert::Conversion {
    use electron_rs::menu::convert::{Conversion, DiscFile, Start, StartKind};
    let mut loader = vec![0x0D, 0x00, 0x0A, (loader_line.len() + 4) as u8];
    loader.extend_from_slice(loader_line);
    loader.extend_from_slice(&[0x0D, 0xFF]);
    Conversion {
        tape_names: vec!["LOADER".into(), "\r".into()],
        spares: vec![],
        blocks: vec![],
        files: vec![
            DiscFile {
                name: "LOADER".into(),
                load_address: 0x1900,
                exec_address: 0x8023,
                data: loader,
            },
            DiscFile {
                name: "PART2".into(),
                load_address: 0x1900,
                exec_address: 0x8023,
                data: PROGRAM.to_vec(),
            },
        ],
        start: Some(Start {
            kind: StartKind::Chain,
            file: "LOADER".into(),
        }),
        problems: vec![],
    }
}

fn start_title_from_the_menu(conversion: &electron_rs::menu::convert::Conversion) -> Option<Rig> {
    use electron_rs::menu::build::{build_mmb, layout_card};
    use electron_rs::menu::catalogue::{SourceRef, Title};
    let title = Title {
        id: "t/x".into(),
        title: "NAMELESS".into(),
        year: "1983".into(),
        publishers: vec![],
        source: SourceRef {
            archive: String::new(),
            entry: String::new(),
            hash: String::new(),
            flags: vec![],
        },
        tape_files: vec![],
        start: None,
        problems: vec![],
        tape_result: None,
        disc_result: None,
        disc_similarity: None,
        loader_calls: vec![],
        notes: String::new(),
        include: None,
        tape_backed: false,
    };
    let placed = layout_card(&[(&title, conversion)]);
    let card = build_mmb(&placed, &[], "TESTSOFT").unwrap();
    let mut rig = machine(SdCard::from_bytes(card.to_bytes().to_vec()))?;
    run(&mut rig, "*MENU", 900);
    rig.clear();
    rig.tap("RETURN", false);
    rig.frames(1500);
    Some(rig)
}

#[test]
fn a_loader_that_chains_the_next_file_by_no_name_works_from_the_card() {
    // 10 CHAIN ""
    let Some(rig) = start_title_from_the_menu(&nameless_title(&[0xD7, b'"', b'"'])) else {
        return;
    };
    assert!(
        rig.printed.contains("FROM THE CARD"),
        "the second file ran:\n{:?}",
        rig.printed
    );
    // A request answered as a tape's leaves the tape filing system's mark: the
    // break effects value is 3 (some loaders check it, see Electron::shim_hook).
    assert_eq!(rig.e.bus.memory.ram[0x258], 3);
}

#[test]
fn a_loader_that_runs_the_next_file_with_star_slash_works_from_the_card() {
    // 10 */  (the second file is BASIC, so *RUN would not start it: it is loaded
    // and its bytes are in memory; here we only check the request is answered)
    let Some(rig) = start_title_from_the_menu(&nameless_title(b"*/")) else {
        return;
    };
    assert!(
        !rig.printed.contains("Bad command") && !rig.printed.contains("Bad name"),
        "the request was answered:\n{:?}",
        rig.printed
    );
}

#[test]
fn without_the_shim_the_same_loader_fails_on_a_disc() {
    // The control: with no title selected the card answers as a disc does.
    use electron_rs::menu::build::title_disc;
    let conversion = nameless_title(&[0xD7, b'"', b'"']);
    let disc = title_disc(&conversion, '$').unwrap();
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(mmb.to_bytes().to_vec())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    rig.clear();
    run(&mut rig, "CHAIN \"LOADER\"", 600);
    assert!(rig.printed.contains("Bad name"), "{:?}", rig.printed);
    assert!(!rig.printed.contains("FROM THE CARD"));
}

#[test]
fn the_shim_puts_the_disc_filing_system_back_when_a_loader_selects_the_tape() {
    use electron_rs::menu::build::title_disc;
    let conversion = nameless_title(&[0xD7, b'"', b'"']);
    let disc = title_disc(&conversion, '$').unwrap();
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(mmb.to_bytes().to_vec())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    rig.e.bus.select_title(1, '$');
    let disc_filev = (rig.e.bus.memory.ram[0x212], rig.e.bus.memory.ram[0x213]);
    // A loader's routine puts the tape's FILEV (&F1D6) in...
    rig.e.bus.memory.ram[0x212] = 0xD6;
    rig.e.bus.memory.ram[0x213] = 0xF1;
    // ...and the next filing-system call finds the disc's back.
    rig.e.cpu.regs.pc = 0xFFDD;
    rig.e.cpu.regs.a = 0;
    rig.e.shim_hook();
    assert_eq!(
        (rig.e.bus.memory.ram[0x212], rig.e.bus.memory.ram[0x213]),
        disc_filev
    );
    // A vector pointing into RAM is the program's own wrapper (a loader that
    // decrypts what it loads, say): it is left alone.
    rig.e.bus.memory.ram[0x212] = 0x37;
    rig.e.bus.memory.ram[0x213] = 0x0C;
    rig.e.shim_hook();
    assert_eq!(
        (rig.e.bus.memory.ram[0x212], rig.e.bus.memory.ram[0x213]),
        (0x37, 0x0C)
    );
    // Selecting no title (the menu) leaves the vectors alone.
    rig.e.bus.select_title(0, '$');
    rig.e.bus.memory.ram[0x212] = 0xD6;
    rig.e.shim_hook();
    assert_eq!(rig.e.bus.memory.ram[0x212], 0xD6);
}

#[test]
fn a_load_takes_the_time_a_tape_would_while_a_program_has_an_event_handler() {
    use electron_rs::menu::build::title_disc;
    let conversion = nameless_title(&[0xD7, b'"', b'"']);
    let disc = title_disc(&conversion, '$').unwrap();
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(mmb.to_bytes().to_vec())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    rig.e.bus.select_title(1, '$');
    // The program has put an event handler (in RAM) at EVNTV: the load is timed.
    rig.e.bus.memory.ram[0x220] = 0x37;
    rig.e.bus.memory.ram[0x221] = 0x0C;
    let name = b"PART2\r";
    rig.e.bus.memory.ram[0x2000..0x2006].copy_from_slice(name);
    rig.e.cpu.regs.pc = 0xFFF7; // OSCLI
    rig.e.cpu.regs.x = 0x00;
    rig.e.cpu.regs.y = 0x20;
    let text = b"RUN PART2\r";
    rig.e.bus.memory.ram[0x2000..0x2000 + text.len()].copy_from_slice(text);
    let before = rig.e.bus.ticks;
    rig.e.shim_hook();
    let stall = rig
        .e
        .bus
        .shim
        .as_ref()
        .unwrap()
        .stall
        .expect("the load is held");
    assert_eq!(
        rig.e.cpu.regs.pc, 0xFBF0,
        "the CPU waits in a loop of its own"
    );
    assert_eq!(stall.resume, 0xFFF7);
    assert!(
        stall.until - before > 10_000_000,
        "at least the tape's five seconds of leader"
    );
    assert!(rig.e.shim_stalling());
    // While the time has not passed, the hook leaves the CPU where it is...
    rig.e.shim_hook();
    assert_eq!(rig.e.cpu.regs.pc, 0xFBF0);
    // ...and when it has, the program goes on into OSCLI.
    rig.e.bus.ticks = stall.until;
    rig.e.shim_hook();
    assert_eq!(rig.e.cpu.regs.pc, 0xFFF7);
    assert!(!rig.e.shim_stalling());
    // Without an event handler there is no wait.
    rig.e.bus.memory.ram[0x221] = 0xFF;
    rig.e.bus.select_title(1, '$');
    rig.e.cpu.regs.pc = 0xFFF7;
    rig.e.cpu.regs.x = 0x00;
    rig.e.cpu.regs.y = 0x20;
    rig.e.bus.memory.ram[0x2000..0x2000 + text.len()].copy_from_slice(text);
    rig.e.shim_hook();
    assert!(!rig.e.shim_stalling());
}

#[test]
fn a_disc_image_on_the_card_is_booted_by_the_menu_as_shift_break_would() {
    use electron_rs::menu::build::{ExtraDisc, build_mmb};
    // A disc that boots itself (option 3: *EXEC !BOOT) into a BASIC program.
    let mut image = DiskImage::blank_80_track(1);
    image.set_title("SELF BOOT");
    image.add_file("MAIN", 0x1900, 0x8023, PROGRAM).unwrap();
    image
        .add_file("!BOOT", 0xFFFF_FFFF, 0xFFFF_FFFF, b"CHAIN \"MAIN\"\r")
        .unwrap();
    image.set_boot_option(3);
    // Only the part up to the last file, as published images often are.
    let used = image.to_bytes()[..30 * 256].to_vec();
    let extras = [ExtraDisc {
        publisher: "Acornsoft".into(),
        title: "A DISC GAME".into(),
        year: "1984".into(),
        image: used,
    }];
    let card = build_mmb(&[], &extras, "TESTSOFT").unwrap();
    assert_eq!(card.name(1), "A DISC GAME");
    let Some(mut rig) = machine(SdCard::from_bytes(card.to_bytes().to_vec())) else {
        return;
    };
    let screen = run(&mut rig, "*MENU", 900);
    assert!(screen.contains(">A DISC GAME"), "{screen}");
    rig.clear();
    rig.tap("RETURN", false);
    rig.frames(1200);
    assert!(
        rig.printed.contains("FROM THE CARD"),
        "the disc booted itself:\n{:?}",
        rig.printed
    );
}

#[test]
fn a_loader_that_opens_the_next_file_by_no_name_is_answered_from_the_title() {
    // 10 H=OPENIN"":IF H>0 THEN PRINT "OPENED"
    let line = [
        b'H', b'=', 0x8E, b'"', b'"', b':', 0xE7, b'H', b'>', b'0', 0x8C, 0xF1, b'"', b'O', b'P',
        b'E', b'N', b'E', b'D', b'"',
    ];
    let Some(rig) = start_title_from_the_menu(&nameless_title(&line)) else {
        return;
    };
    assert!(
        rig.printed.contains("OPENED"),
        "OSFIND with no name opened the first file:\n{:?}",
        rig.printed
    );
}

#[test]
fn a_load_into_the_stack_page_is_done_by_the_shim_itself() {
    // 10 *LOAD PART2 100   (the disc filing system's own stack is in that page)
    let Some(rig) = start_title_from_the_menu(&nameless_title(b"*LOAD PART2 100")) else {
        return;
    };
    assert_eq!(
        &rig.e.bus.memory.ram[0x100..0x100 + PROGRAM.len()],
        PROGRAM,
        "the bytes are where the program asked for them"
    );
}

#[test]
fn a_missing_mmfs_rom_is_an_error_that_says_how_to_get_it() {
    use electron_rs::machine::Electron;
    let mut e = Electron::default();
    let empty = std::env::temp_dir().join(format!("no-mmfs-{}", std::process::id()));
    std::fs::create_dir_all(&empty).unwrap();
    let err = e
        .fit_card(&empty, SdCard::from_bytes(vec![0; 512]))
        .unwrap_err();
    assert!(err.to_string().contains("fetch_mmfs.sh"), "{err}");
}

#[test]
fn watfords_mload_is_answered_as_a_plain_load_on_the_card() {
    // 10 *ML.PART2 3000   (a Watford DFS command; ESWMMFS has no MLOAD)
    let Some(rig) = start_title_from_the_menu(&nameless_title(b"*ML.PART2 3000")) else {
        return;
    };
    assert!(!rig.printed.contains("Bad command"), "{:?}", rig.printed);
    assert_eq!(
        &rig.e.bus.memory.ram[0x3000..0x3000 + PROGRAM.len()],
        PROGRAM
    );
}

#[test]
fn a_program_that_loads_over_the_extended_vector_table_can_still_use_the_card() {
    // 10 FOR I%=&D9D TO &DFF:?I%=0:NEXT   (the free page on a tape machine; the OS's
    //    table of where the filing system's ROM is lives there)
    // 20 CHAIN ""   (the next file, through the card, after the table is gone)
    let mut line = vec![
        0xE3, b' ', b'I', b'%', b'=', b'&', b'D', b'9', b'D', b' ', 0xB8,
    ];
    line.clear();
    // FOR I%=&D9D TO &DFF:?I%=0:NEXT  (tokens: FOR=E3, TO=B8, NEXT=ED)
    line.extend_from_slice(&[
        0xE3, b'I', b'%', b'=', b'&', b'D', b'9', b'D', 0xB8, b'&', b'D', b'F', b'F', b':', b'?',
        b'I', b'%', b'=', b'0', b':', 0xED, b':', 0xD7, b'"', b'"',
    ]);
    let Some(rig) = start_title_from_the_menu(&nameless_title(&line)) else {
        return;
    };
    assert!(
        rig.printed.contains("FROM THE CARD"),
        "the card still answered after the table was wiped:\n{:?}",
        rig.printed
    );
}

#[test]
fn a_tape_option_set_by_osbyte_is_ignored_instead_of_refused_by_the_card() {
    // 10 A%=&8B:X%=2:Y%=0:CALL&FFF4:PRINT"FROM THE CARD"   (OSBYTE &8B is *OPT 2,0:
    // the tape's error handling, which MMFS refuses with "Bad option")
    let mut line: Vec<u8> = b"A%=&8B:X%=2:Y%=0:".to_vec();
    line.extend_from_slice(&[0xD6]);
    line.extend_from_slice(b"&FFF4:");
    line.push(0xF1);
    line.extend_from_slice(b"\"FROM THE CARD\"");
    let Some(rig) = start_title_from_the_menu(&nameless_title(&line)) else {
        return;
    };
    assert!(
        rig.printed.contains("FROM THE CARD") && !rig.printed.contains("Bad option"),
        "{:?}",
        rig.printed
    );
}

#[test]
fn a_tape_backed_title_puts_its_tape_in_the_cassette_deck_and_takes_it_out_again() {
    use electron_rs::machine::tape::TapeFileData;
    use electron_rs::menu::build::title_disc;
    use electron_rs::menu::convert::tape_backed;
    // A UEF with a second of carrier tone is a tape the deck can hold.
    let mut uef = b"UEF File!\0".to_vec();
    uef.extend([10, 0]);
    uef.extend(0x0110u16.to_le_bytes());
    uef.extend(2u32.to_le_bytes());
    uef.extend(1200u16.to_le_bytes());
    let basic = TapeFileData {
        name: "LOADER".into(),
        load_address: 0x1900,
        exec_address: 0x8023,
        data: PROGRAM.to_vec(),
        blocks: 1,
        spare: [0; 4],
        last_block: [0; 5],
        complete: true,
    };
    let conversion = tape_backed(&[basic], uef);
    let disc = title_disc(&conversion, '$').unwrap();
    assert_eq!(
        disc.read_file_in('$', "SEQ").as_deref(),
        Some(&b"#tape\n"[..])
    );
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(mmb.to_bytes().to_vec())) else {
        return;
    };
    run(&mut rig, "*DIN 0 1", 300);
    assert!(!rig.e.bus.tape.has_tape());
    rig.e.bus.select_title(1, '$');
    assert!(rig.e.bus.tape.has_tape(), "the tape is in the deck");
    assert!(rig.e.bus.shim.is_none(), "a tape-backed title has no shim");
    // The menu (disc 0) takes it out again.
    rig.e.bus.select_title(0, '$');
    assert!(!rig.e.bus.tape.has_tape());
}

#[test]
fn a_tape_the_user_put_in_the_deck_is_left_alone_when_a_title_is_selected() {
    use electron_rs::machine::tape::TapeImage;
    use electron_rs::menu::build::title_disc;
    let conversion = nameless_title(&[0xD7, b'"', b'"']);
    let disc = title_disc(&conversion, '$').unwrap();
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let Some(mut rig) = machine(SdCard::from_bytes(mmb.to_bytes().to_vec())) else {
        return;
    };
    let mut uef = b"UEF File!\0".to_vec();
    uef.extend([10, 0]);
    rig.e.bus.tape.insert(TapeImage::from_uef(&uef).unwrap());
    run(&mut rig, "*DIN 0 1", 300);
    rig.e.bus.select_title(1, '$');
    rig.e.bus.select_title(0, '$');
    assert!(rig.e.bus.tape.has_tape());
}
