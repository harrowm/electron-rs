//! Laying the titles out on discs and writing the menu program.
//!
//! Every disc in the series carries the same menu (so any of them can be put
//! in the drive first) and the files of some of the titles. Each title lives in
//! its own DFS directory (`A`, `B`, ...) so that files with the same name in
//! different titles do not clash, and the menu starts it with `*DIR` and then
//! `CHAIN` or `*RUN`. A title on another disc is asked for by number.

use super::catalogue::Title;
use super::convert::{Conversion, StartKind};
use crate::machine::disk::DiskImage;
use crate::machine::mmb::{self, Mmb};
use crate::machine::tapeshim::TapeShim;

/// Directory letters, one per title on a disc.
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// A disc's catalogue holds 31 files; `!BOOT` is one.
const FILES_PER_DISC: usize = 30;
/// Sectors on an 80 track disc side, less the two for the catalogue.
const SECTORS_PER_DISC: usize = 798;

/// Add the `SEQ` file: the files in tape order with the names they had on the
/// tape, which the emulator's tape-on-disc shim reads (see `machine/tapeshim.rs`).
pub fn add_seq(disc: &mut DiskImage, conversion: &Conversion) -> Result<(), String> {
    let pairs: Vec<(&str, &str, usize)> = conversion
        .files
        .iter()
        .zip(&conversion.tape_names)
        .map(|(f, t)| (f.name.as_str(), t.as_str(), f.data.len()))
        .collect();
    if pairs.is_empty() {
        return Ok(());
    }
    disc.add_file("SEQ", 0, 0, TapeShim::seq_text(pairs).as_bytes())
}

/// Make a disc with a title's files in directory `directory`.
pub fn title_disc(conversion: &Conversion, directory: char) -> Result<DiskImage, String> {
    let mut disc = DiskImage::blank_80_track(1);
    for f in &conversion.files {
        disc.add_file_in(directory, &f.name, f.load_address, f.exec_address, &f.data)?;
    }
    add_seq(&mut disc, conversion)?;
    Ok(disc)
}

fn sectors(bytes: usize) -> usize {
    bytes.div_ceil(256)
}

/// What the layout needs to know about a title.
pub struct Placed<'a> {
    pub title: &'a Title,
    pub conversion: &'a Conversion,
    pub disc: usize,
    pub directory: char,
}

/// Decide which disc and directory each title goes on: titles in order, a new
/// disc when the files, sectors or directory letters run out. `reserved`
/// sectors are kept free on every disc for the menu.
pub fn layout<'a>(items: &[(&'a Title, &'a Conversion)], reserved: usize) -> Vec<Placed<'a>> {
    let mut placed = Vec::new();
    let (mut disc, mut files, mut used, mut letters) = (1, 1usize, reserved, 0usize);
    for (title, conversion) in items {
        let need_files = conversion.files.len();
        let need_sectors: usize = conversion.files.iter().map(|f| sectors(f.data.len())).sum();
        let fits = files + need_files <= FILES_PER_DISC
            && used + need_sectors <= SECTORS_PER_DISC
            && letters < LETTERS.len();
        if !fits {
            disc += 1;
            (files, used, letters) = (1, reserved, 0);
        }
        placed.push(Placed {
            title,
            conversion,
            disc,
            directory: LETTERS.as_bytes()[letters] as char,
        });
        files += need_files;
        used += need_sectors;
        letters += 1;
    }
    placed
}

/// One line of the menu: what is shown and how to start it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub title: String,
    pub year: String,
    /// The disc it is on (a floppy's number, or a disc number on the card).
    pub disc: usize,
    pub directory: String,
    /// `C` chain a BASIC program, `R` run machine code, `B` boot the disc (`*DBOOT`).
    pub kind: &'static str,
    pub file: String,
}

impl From<&Placed<'_>> for MenuEntry {
    fn from(p: &Placed<'_>) -> MenuEntry {
        let start = p.conversion.start.as_ref();
        MenuEntry {
            title: p.title.title.clone(),
            year: p.title.year.clone(),
            disc: p.disc,
            directory: p.directory.to_string(),
            kind: match start.map(|s| s.kind) {
                Some(StartKind::Chain) => "C",
                _ => "R",
            },
            file: start.map_or(String::new(), |s| s.file.clone()),
        }
    }
}

/// A BASIC string literal.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// What the discs are kept on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    /// Floppy discs, one at a time in a drive: the menu asks for the right one.
    Floppies,
    /// An SD card with an MMB (see [`crate::machine::mmb`]): every title is a
    /// disc on the card and the menu mounts it with `*DIN`.
    Card,
}

/// The menu: BBC BASIC lines, typed into the machine by `*EXEC !BOOT`, which
/// reads and starts the program. `disc` is the number of the disc it is on.
pub fn menu_program(entries: &[MenuEntry], disc: usize, name: &str, medium: Medium) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut add = |line: &str| lines.push(line.to_string());
    add("NEW");
    add("5*FX4,1");
    add("10MODE 6:ON ERROR GOTO 900");
    add("15?&FC9F=0");
    add(&format!(
        "20DIM T$({n}),Y$({n}),D%({n}),R$({n}),K$({n}),F$({n})",
        n = entries.len() + 1
    ));
    add("30READ N%:FOR I%=1 TO N%:READ T$(I%),Y$(I%),D%(I%),R$(I%),K$(I%),F$(I%):NEXT");
    add(&format!("40DISC%={disc}:S%=1:P%=0"));
    add("100CLS:VDU 23,1,0;0;0;0;");
    add(&format!(
        "110PRINT TAB(0,0);{}; \" disc \";DISC%",
        quoted(name)
    ));
    add("120FOR I%=0 TO 19:J%=P%*20+I%+1:PRINT TAB(0,I%+2);");
    add("130IF J%>N% THEN PRINT SPC(39):GOTO 150");
    add("140IF J%=S% THEN PRINT \">\"; ELSE PRINT \" \";");
    add("142PRINT LEFT$(T$(J%)+STRING$(28,\" \"),28);\" \";Y$(J%);\" \";");
    match medium {
        Medium::Floppies => add("144IF D%(J%)=DISC% THEN PRINT \"  \" ELSE PRINT \"D\";D%(J%)"),
        Medium::Card => add("144PRINT"),
    }
    add("150NEXT");
    add("160PRINT TAB(0,23);\"UP/DOWN  LEFT/RIGHT page  RETURN\";");
    add("200G%=GET:IF G%=139 AND S%>1 THEN S%=S%-1");
    add("210IF G%=138 AND S%<N% THEN S%=S%+1");
    add("220IF G%=137 AND S%+20<=N% THEN S%=S%+20");
    add("230IF G%=136 AND S%>20 THEN S%=S%-20");
    add("240P%=(S%-1) DIV 20:IF G%<>13 THEN 120");
    match medium {
        Medium::Floppies => add(
            "300IF D%(S%)<>DISC% THEN CLS:PRINT \"Put disc \";D%(S%);\" in the drive\":PRINT \"and press a key\":A%=GET:*EXEC !BOOT",
        ),
        // Mount the title's disc and tell the emulator which title it is (the
        // tape-on-disc shim reads its SEQ file); the menu disc itself has none.
        Medium::Card => add("300OSCLI(\"DIN 0 \"+STR$(D%(S%))):?&FC9F=D%(S%)"),
    }
    add("310*FX4,0");
    // A disc image that boots itself (Elite from its own disc): boot it as Shift-Break would.
    add("312IF K$(S%)=\"B\" THEN OSCLI(\"DBOOT \"+STR$(D%(S%))):END");
    add("315OSCLI(\"DIR \"+R$(S%)):IF K$(S%)=\"C\" THEN CHAIN F$(S%) ELSE OSCLI(\"RUN \"+F$(S%))");
    add("900*FX4,0");
    add("905MODE 6:REPORT:PRINT:END");
    add(&format!("1000DATA {}", entries.len()));
    for (i, e) in entries.iter().enumerate() {
        add(&format!(
            "{}DATA {},{},{},{},{},{}",
            1001 + i,
            quoted(&e.title),
            quoted(&e.year),
            e.disc,
            quoted(&e.directory),
            quoted(e.kind),
            quoted(&e.file),
        ));
    }
    add("RUN");
    lines.iter().map(|l| format!("{l}\r")).collect()
}

/// Lay the titles out for a card: one disc each (disc 0 is the menu), all in
/// directory `$`.
pub fn layout_card<'a>(items: &[(&'a Title, &'a Conversion)]) -> Vec<Placed<'a>> {
    items
        .iter()
        .enumerate()
        .map(|(i, (title, conversion))| Placed {
            title,
            conversion,
            disc: i + 1,
            directory: '$',
        })
        .collect()
}

/// Where the `MENU` command program loads and runs.
const MENU_LOAD: u32 = 0x0E00;

/// The machine code of the `MENU` command: `LDX #lo`, `LDY #hi`, `JMP &FFF7`
/// (OSCLI), then the text it points at.
fn menu_command() -> Vec<u8> {
    let text = b"EXEC !BOOT\r";
    let at = MENU_LOAD + 7;
    let mut code = vec![0xA2, at as u8, 0xA0, (at >> 8) as u8, 0x4C, 0xF7, 0xFF];
    code.extend_from_slice(text);
    code
}

/// A disc image to put on the card as it is (not made from a tape): a game that
/// is published as a disc and boots itself.
#[derive(Clone, Debug)]
pub struct ExtraDisc {
    pub title: String,
    pub year: String,
    pub image: Vec<u8>,
}

/// Build the MMB for a card: the menu on disc 0, then a disc for every title (made
/// from its tape) and every extra disc image, in alphabetical order of title.
pub fn build_mmb(
    placed: &[Placed],
    extras: &[ExtraDisc],
    series_name: &str,
) -> Result<Mmb, String> {
    let total = placed.len() + extras.len();
    if total >= mmb::MAX_DISCS {
        return Err(format!(
            "{total} titles do not fit on a card (the MMB holds {})",
            mmb::MAX_DISCS - 1
        ));
    }
    enum Source<'a, 'b> {
        Tape(&'a Placed<'b>),
        Disc(&'a ExtraDisc),
    }
    let mut items: Vec<(String, Source)> = placed
        .iter()
        .map(|p| (p.title.title.clone(), Source::Tape(p)))
        .chain(extras.iter().map(|d| (d.title.clone(), Source::Disc(d))))
        .collect();
    items.sort_by_key(|(title, _)| title.to_lowercase());
    // The menu's lines, with the disc numbers the sorted order gives.
    let entries: Vec<MenuEntry> = items
        .iter()
        .enumerate()
        .map(|(i, (_, source))| match source {
            Source::Tape(p) => MenuEntry {
                disc: i + 1,
                directory: "$".into(),
                ..MenuEntry::from(*p)
            },
            Source::Disc(d) => MenuEntry {
                title: d.title.clone(),
                year: d.year.clone(),
                disc: i + 1,
                directory: "$".into(),
                kind: "B",
                file: String::new(),
            },
        })
        .collect();
    let mut card = Mmb::new();
    let mut menu = DiskImage::blank_80_track(1);
    let text = menu_program(&entries, 0, series_name, Medium::Card);
    menu.add_file("!BOOT", 0xFFFF_FFFF, 0xFFFF_FFFF, text.as_bytes())?;
    // `*MENU` runs this tiny program, which does `*EXEC !BOOT` (an unrecognised
    // star command is tried as a file in the library, which is this disc).
    menu.add_file("MENU", MENU_LOAD, MENU_LOAD, &menu_command())?;
    menu.set_title("MENU");
    menu.set_boot_option(3);
    card.set_disc(0, "MENU", &menu, mmb::READ_WRITE)?;
    for (i, (_, source)) in items.iter().enumerate() {
        let (name, disc) = match source {
            Source::Tape(p) => {
                let mut disc = DiskImage::blank_80_track(1);
                for f in &p.conversion.files {
                    disc.add_file(&f.name, f.load_address, f.exec_address, &f.data)?;
                }
                add_seq(&mut disc, p.conversion)?;
                let name: String = p.title.title.chars().take(12).collect();
                disc.set_title(&name);
                (name, disc)
            }
            Source::Disc(d) => {
                let mut bytes = d.image.clone();
                // A disc image may be shorter than a whole disc: pad it.
                bytes.resize(mmb::DISC_BYTES.max(bytes.len()), 0);
                if bytes.len() != mmb::DISC_BYTES {
                    return Err(format!(
                        "{}: a disc image of {} bytes does not fit a slot",
                        d.title,
                        d.image.len()
                    ));
                }
                let disc = DiskImage::from_bytes(bytes, 1)?;
                (d.title.chars().take(12).collect(), disc)
            }
        };
        card.set_disc(i + 1, &name, &disc, mmb::READ_WRITE)?;
    }
    Ok(card)
}

/// A disc of the series.
pub struct BuiltDisc {
    pub number: usize,
    pub image: DiskImage,
}

/// Build every disc: the titles' files and the menu on each.
pub fn build_discs(placed: &[Placed], series_name: &str) -> Result<Vec<BuiltDisc>, String> {
    let count = placed.iter().map(|p| p.disc).max().unwrap_or(1);
    (1..=count)
        .map(|number| {
            let mut image = DiskImage::blank_80_track(1);
            let entries: Vec<MenuEntry> = placed.iter().map(MenuEntry::from).collect();
            let menu = menu_program(&entries, number, series_name, Medium::Floppies);
            image.add_file("!BOOT", 0xFFFF_FFFF, 0xFFFF_FFFF, menu.as_bytes())?;
            for p in placed.iter().filter(|p| p.disc == number) {
                for f in &p.conversion.files {
                    image.add_file_in(
                        p.directory,
                        &f.name,
                        f.load_address,
                        f.exec_address,
                        &f.data,
                    )?;
                }
            }
            image.set_title(&format!("ELK{number:02}"));
            image.set_boot_option(3);
            Ok(BuiltDisc { number, image })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::catalogue::{SourceRef, Title};
    use crate::menu::convert::{DiscFile, Start};

    fn entries_of(placed: &[Placed]) -> Vec<MenuEntry> {
        placed.iter().map(MenuEntry::from).collect()
    }

    fn title(name: &str) -> Title {
        Title {
            id: format!("x/{name}"),
            title: name.to_string(),
            year: "1983".into(),
            publishers: vec!["X".into()],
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
        }
    }

    fn conversion(files: usize, bytes: usize, kind: StartKind) -> Conversion {
        Conversion {
            tape_names: vec![],
            files: (0..files)
                .map(|i| DiscFile {
                    name: format!("F{i}"),
                    load_address: 0x2000,
                    exec_address: 0x2000,
                    data: vec![i as u8; bytes],
                })
                .collect(),
            start: Some(Start {
                kind,
                file: "F0".into(),
            }),
            problems: vec![],
        }
    }

    #[test]
    fn titles_fill_a_disc_then_move_to_the_next() {
        let titles: Vec<Title> = (0..6).map(|i| title(&format!("T{i}"))).collect();
        let big = conversion(1, 90_000, StartKind::Run); // 352 sectors
        let items: Vec<_> = titles.iter().map(|t| (t, &big)).collect();
        let placed = layout(&items, 20);
        let discs: Vec<usize> = placed.iter().map(|p| p.disc).collect();
        assert_eq!(discs, [1, 1, 2, 2, 3, 3], "two big titles to a disc");
        assert_eq!(placed[0].directory, 'A');
        assert_eq!(placed[1].directory, 'B');
        assert_eq!(placed[2].directory, 'A', "letters start again on each disc");
    }

    #[test]
    fn the_file_count_and_the_letters_also_limit_a_disc() {
        let titles: Vec<Title> = (0..30).map(|i| title(&format!("T{i}"))).collect();
        let small = conversion(1, 10, StartKind::Run);
        let items: Vec<_> = titles.iter().map(|t| (t, &small)).collect();
        let placed = layout(&items, 10);
        assert_eq!(
            placed.iter().filter(|p| p.disc == 1).count(),
            26,
            "26 letters"
        );
        let many = conversion(10, 10, StartKind::Run);
        let items: Vec<_> = titles.iter().take(5).map(|t| (t, &many)).collect();
        let placed = layout(&items, 10);
        assert_eq!(
            placed.iter().filter(|p| p.disc == 1).count(),
            2,
            "30 files a disc"
        );
    }

    #[test]
    fn the_menu_lists_every_title_with_how_to_start_it() {
        let (a, b) = (title("ARCADIANS"), title("PLANET \"X\""));
        let (ca, cb) = (
            conversion(2, 300, StartKind::Chain),
            conversion(1, 300, StartKind::Run),
        );
        let placed = layout(&[(&a, &ca), (&b, &cb)], 10);
        let text = menu_program(&entries_of(&placed), 1, "ACORNSOFT", Medium::Floppies);
        assert!(text.starts_with("NEW\r") && text.ends_with("RUN\r"));
        assert!(text.contains("1000DATA 2\r"));
        assert!(text.contains("1001DATA \"ARCADIANS\",\"1983\",1,\"A\",\"C\",\"F0\"\r"));
        assert!(text.contains("\"PLANET \"\"X\"\"\""), "quotes are doubled");
        assert!(text.contains("DISC%=1"));
        assert!(!text.contains('\n'), "lines end in CR, as *EXEC wants");
    }

    #[test]
    fn built_discs_carry_the_menu_and_the_titles_files() {
        let (a, b) = (title("A"), title("B"));
        let big = conversion(1, 150_000, StartKind::Run);
        let placed = layout(&[(&a, &big), (&b, &big)], 20);
        let discs = build_discs(&placed, "TEST").unwrap();
        assert_eq!(discs.len(), 2);
        for d in &discs {
            let cat = d.image.catalogue();
            assert!(cat.iter().any(|f| f.name == "!BOOT"));
            assert!(cat.iter().any(|f| f.directory == 'A' && f.name == "F0"));
        }
        let first = discs[0].image.catalogue();
        assert!(
            first
                .iter()
                .all(|f| f.name == "!BOOT" || f.directory == 'A')
        );
        assert!(
            discs[0].image.to_bytes()[256 + 6] & 0x30 == 0x30,
            "boot option 3"
        );
    }

    #[test]
    fn a_card_has_the_menu_on_disc_zero_and_a_disc_for_each_title() {
        let (a, b) = (title("ARCADIANS"), title("PLANETOID"));
        let (ca, cb) = (
            conversion(2, 300, StartKind::Chain),
            conversion(1, 3000, StartKind::Run),
        );
        let placed = layout_card(&[(&a, &ca), (&b, &cb)]);
        assert_eq!(placed.iter().map(|p| p.disc).collect::<Vec<_>>(), [1, 2]);
        let card = build_mmb(&placed, &[], "ACORNSOFT").unwrap();
        assert_eq!(card.formatted_discs(), 3);
        assert_eq!(card.name(0), "MENU");
        assert_eq!(card.name(2), "PLANETOID");
        let menu = card.disc(0).unwrap();
        let names: Vec<String> = menu.catalogue().into_iter().map(|f| f.name).collect();
        assert!(names.contains(&"!BOOT".to_string()) && names.contains(&"MENU".to_string()));
        assert_eq!(card.disc(1).unwrap().catalogue().len(), 2, "both files");
        // The menu mounts a title with *DIN rather than asking for a disc.
        let text = menu_program(&entries_of(&placed), 0, "ACORNSOFT", Medium::Card);
        assert!(text.contains("DIN 0 \"+STR$(D%(S%))"));
        assert!(!text.contains("Put disc"));
        assert!(text.contains("1001DATA \"ARCADIANS\",\"1983\",1,\"$\",\"C\",\"F0\"\r"));
    }

    #[test]
    fn too_many_titles_for_a_card_are_refused() {
        let t = title("X");
        let c = conversion(1, 10, StartKind::Run);
        let items: Vec<_> = (0..511).map(|_| (&t, &c)).collect();
        assert!(build_mmb(&layout_card(&items), &[], "X").is_err());
    }

    #[test]
    fn a_title_disc_has_its_files_in_the_directory() {
        let c = conversion(3, 500, StartKind::Run);
        let disc = title_disc(&c, 'Q').unwrap();
        let cat = disc.catalogue();
        assert_eq!(cat.len(), 3);
        assert!(cat.iter().all(|f| f.directory == 'Q'));
        let too_big = conversion(1, 300_000, StartKind::Run);
        assert!(title_disc(&too_big, 'A').is_err());
    }
}
