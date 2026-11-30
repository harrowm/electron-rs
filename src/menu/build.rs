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

/// Directory letters, one per title on a disc.
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// A disc's catalogue holds 31 files; `!BOOT` is one.
const FILES_PER_DISC: usize = 30;
/// Sectors on an 80 track disc side, less the two for the catalogue.
const SECTORS_PER_DISC: usize = 798;

/// Make a disc with a title's files in directory `directory`.
pub fn title_disc(conversion: &Conversion, directory: char) -> Result<DiskImage, String> {
    let mut disc = DiskImage::blank_80_track(1);
    for f in &conversion.files {
        disc.add_file_in(directory, &f.name, f.load_address, f.exec_address, &f.data)?;
    }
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

/// A BASIC string literal.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The menu: BBC BASIC lines, typed into the machine by `*EXEC !BOOT`, which
/// reads and starts the program. `disc` is the number of the disc it is on.
pub fn menu_program(placed: &[Placed], disc: usize, name: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut add = |line: &str| lines.push(line.to_string());
    add("NEW");
    add("5*FX4,1");
    add("10MODE 6:ON ERROR GOTO 900");
    add(&format!(
        "20DIM T$({n}),Y$({n}),D%({n}),R$({n}),K$({n}),F$({n})",
        n = placed.len() + 1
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
    add("144IF D%(J%)=DISC% THEN PRINT \"  \" ELSE PRINT \"D\";D%(J%)");
    add("150NEXT");
    add("160PRINT TAB(0,23);\"UP/DOWN  LEFT/RIGHT page  RETURN\";");
    add("200G%=GET:IF G%=139 AND S%>1 THEN S%=S%-1");
    add("210IF G%=138 AND S%<N% THEN S%=S%+1");
    add("220IF G%=137 AND S%+20<=N% THEN S%=S%+20");
    add("230IF G%=136 AND S%>20 THEN S%=S%-20");
    add("240P%=(S%-1) DIV 20:IF G%<>13 THEN 120");
    add(
        "300IF D%(S%)<>DISC% THEN CLS:PRINT \"Put disc \";D%(S%);\" in the drive\":PRINT \"and press a key\":A%=GET:*EXEC !BOOT",
    );
    add("310*FX4,0");
    add("315OSCLI(\"DIR \"+R$(S%)):IF K$(S%)=\"C\" THEN CHAIN F$(S%) ELSE OSCLI(\"RUN \"+F$(S%))");
    add("900*FX4,0");
    add("905MODE 6:REPORT:PRINT:END");
    add(&format!("1000DATA {}", placed.len()));
    for (i, p) in placed.iter().enumerate() {
        let start = p.conversion.start.as_ref();
        let kind = match start.map(|s| s.kind) {
            Some(StartKind::Chain) => "C",
            _ => "R",
        };
        add(&format!(
            "{}DATA {},{},{},{},{},{}",
            1001 + i,
            quoted(&p.title.title),
            quoted(&p.title.year),
            p.disc,
            quoted(&p.directory.to_string()),
            quoted(kind),
            quoted(start.map_or("", |s| s.file.as_str())),
        ));
    }
    add("RUN");
    lines.iter().map(|l| format!("{l}\r")).collect()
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
            let menu = menu_program(placed, number, series_name);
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
            notes: String::new(),
            include: None,
        }
    }

    fn conversion(files: usize, bytes: usize, kind: StartKind) -> Conversion {
        Conversion {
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
        let text = menu_program(&placed, 1, "ACORNSOFT");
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
