//! The menu discs, run on the real OS, BASIC and DFS: the menu program boots,
//! lists the titles, pages, asks for another disc, and starts a title.

mod common;

use electron_rs::machine::Electron;
use electron_rs::machine::electron::DiscRoms;
use electron_rs::menu::build::{build_discs, layout};
use electron_rs::menu::catalogue::{SourceRef, Title};
use electron_rs::menu::convert::{Conversion, DiscFile, Start, StartKind};
use electron_rs::menu::verify::type_line;

/// `10 PRINT "HI THERE"`, tokenised.
const HI_THERE: &[u8] = &[
    0x0D, 0x00, 0x0A, 0x0F, 0xF1, 0x22, 0x48, 0x49, 0x20, 0x54, 0x48, 0x45, 0x52, 0x45, 0x22, 0x0D,
    0xFF,
];

fn title(name: &str) -> Title {
    Title {
        id: format!("test/{name}"),
        title: name.to_string(),
        year: "1983".into(),
        publishers: vec!["Test".into()],
        source: SourceRef {
            archive: "a".into(),
            entry: "e".into(),
            hash: "h".into(),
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
    }
}

fn conversion(program: &[u8], padding: usize) -> Conversion {
    Conversion {
        tape_names: vec![],
        spares: vec![],
        blocks: vec![],
        files: vec![
            DiscFile {
                name: "MAIN".into(),
                load_address: 0x1900,
                exec_address: 0x8023,
                data: program.to_vec(),
            },
            DiscFile {
                name: "FILLER".into(),
                load_address: 0x2000,
                exec_address: 0x2000,
                data: vec![0; padding],
            },
        ],
        start: Some(Start {
            kind: StartKind::Chain,
            file: "MAIN".into(),
        }),
        problems: vec![],
    }
}

fn machine_with(disc: electron_rs::machine::disk::DiskImage) -> Option<Electron> {
    let roms = DiscRoms {
        dfs_first: true,
        ..DiscRoms::default()
    };
    let mut e = common::booted_with(true, Some(roms), 300)?;
    e.insert_disk(0, disc).unwrap();
    Some(e)
}

fn frames(e: &mut Electron, n: u32) {
    for _ in 0..n {
        e.run_frame();
    }
}

#[test]
fn the_menu_lists_pages_and_starts_a_title_from_its_own_directory() {
    // 30 titles: two pages of the menu, spread over two discs by size.
    let titles: Vec<Title> = (1..=30).map(|i| title(&format!("GAME {i:02}"))).collect();
    let conversions: Vec<Conversion> = (0..30)
        .map(|i| conversion(HI_THERE, if i < 15 { 60_000 } else { 1_000 }))
        .collect();
    let items: Vec<_> = titles.iter().zip(&conversions).collect();
    let placed = layout(&items, 24);
    let discs = build_discs(&placed, "TESTSOFT").unwrap();
    assert!(discs.len() >= 2, "{} discs", discs.len());

    let Some(mut e) = machine_with(discs[0].image.clone()) else {
        return;
    };
    type_line(&mut e, "*EXEC !BOOT");
    frames(&mut e, 900);
    let screen = e.screen_string();
    assert!(screen.contains("TESTSOFT disc 1"), "{screen}");
    assert!(
        screen.contains(">GAME 01"),
        "the first title is selected:\n{screen}"
    );
    assert!(screen.contains("GAME 20"), "twenty to a page:\n{screen}");
    assert!(!screen.contains("GAME 21"), "{screen}");

    // Down moves the marker; Return starts the title in its directory.
    common::tap(&mut e, "DOWN", false);
    frames(&mut e, 30);
    assert!(
        e.screen_string().contains(">GAME 02"),
        "{}",
        e.screen_string()
    );
    common::tap(&mut e, "RETURN", false);
    frames(&mut e, 600);
    let screen = e.screen_string();
    assert!(screen.contains("HI THERE"), "the title ran:\n{screen}");
}

#[test]
fn the_menu_pages_and_asks_for_the_disc_a_title_is_on() {
    let titles: Vec<Title> = (1..=30).map(|i| title(&format!("GAME {i:02}"))).collect();
    let conversions: Vec<Conversion> = (0..30).map(|_| conversion(HI_THERE, 60_000)).collect();
    let items: Vec<_> = titles.iter().zip(&conversions).collect();
    let placed = layout(&items, 24);
    let discs = build_discs(&placed, "TESTSOFT").unwrap();
    let last = discs.len();
    assert!(last >= 5, "{last} discs");
    let Some(mut e) = machine_with(discs[0].image.clone()) else {
        return;
    };
    type_line(&mut e, "*EXEC !BOOT");
    frames(&mut e, 900);
    common::tap(&mut e, "RIGHT", false);
    frames(&mut e, 60);
    let screen = e.screen_string();
    assert!(screen.contains(">GAME 21"), "the next page:\n{screen}");
    assert!(screen.contains("GAME 30"), "{screen}");
    assert!(screen.contains('D'), "titles on other discs are marked");
    // GAME 21 is on a later disc: the menu says which to insert.
    common::tap(&mut e, "RETURN", false);
    frames(&mut e, 60);
    let screen = e.screen_string();
    assert!(screen.contains("Put disc"), "{screen}");
    // Put the disc in and press a key: its menu starts.
    let wanted = placed
        .iter()
        .find(|p| p.title.title == "GAME 21")
        .unwrap()
        .disc;
    e.insert_disk(0, discs[wanted - 1].image.clone()).unwrap();
    common::tap(&mut e, "SPACE", false);
    frames(&mut e, 900);
    assert!(
        e.screen_string()
            .contains(&format!("TESTSOFT disc {wanted}")),
        "{}",
        e.screen_string()
    );
}
