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
pub fn add_seq(
    disc: &mut DiskImage,
    directory: char,
    conversion: &Conversion,
) -> Result<(), String> {
    let text = seq_text(conversion);
    if text.is_empty() {
        return Ok(());
    }
    disc.add_file_in(directory, "SEQ", 0, 0, text.as_bytes())
}

/// The text of a title's `SEQ` file (empty if it has none). A tape-backed title's only says
/// so; the emulator plays the `TAPE` file.
pub fn seq_text(conversion: &Conversion) -> String {
    if conversion.start.as_ref().is_some_and(|s| s.is_tape()) {
        return "#tape\n".to_string();
    }
    let pairs: Vec<(&str, &str, usize)> = conversion
        .files
        .iter()
        .zip(&conversion.tape_names)
        .map(|(f, t)| (f.name.as_str(), t.as_str(), f.data.len()))
        .collect();
    if pairs.is_empty() {
        return String::new();
    }
    TapeShim::seq_text_with_headers(pairs, &conversion.spares, &conversion.blocks)
}

/// Make a disc with a title's files in directory `directory`.
pub fn title_disc(conversion: &Conversion, directory: char) -> Result<DiskImage, String> {
    let mut disc = DiskImage::blank_80_track(1);
    for f in &conversion.files {
        disc.add_file_in(directory, &f.name, f.load_address, f.exec_address, &f.data)?;
    }
    add_seq(&mut disc, directory, conversion)?;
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
    pub publisher: String,
    /// The size of the game's files, in kilobytes.
    pub size_kb: usize,
    /// `T` made from a tape, `D` a disc image.
    pub source: char,
    /// The disc it is on (a floppy's number, or a disc number on the card).
    pub disc: usize,
    pub directory: String,
    /// `C` chain a BASIC program, `R` run machine code, `B` boot the disc (`*DBOOT`), `T` or
    /// `U` play the title's tape (`*TAPE`, then `CHAIN ""` or `*RUN ""`).
    pub kind: &'static str,
    pub file: String,
}

impl From<&Placed<'_>> for MenuEntry {
    fn from(p: &Placed<'_>) -> MenuEntry {
        let start = p.conversion.start.as_ref();
        MenuEntry {
            title: p.title.title.clone(),
            year: p.title.year.clone(),
            publisher: super::tosec::owner_of(&p.title.publishers),
            size_kb: p
                .conversion
                .files
                .iter()
                .map(|f| f.data.len())
                .sum::<usize>()
                .div_ceil(1024),
            source: 'T',
            disc: p.disc,
            directory: p.directory.to_string(),
            kind: match start.map(|s| s.kind) {
                Some(StartKind::Chain) => "C",
                Some(StartKind::TapeChain) => "T",
                Some(StartKind::TapeRun) => "U",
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

/// The sectors the floppy menu program (`!BOOT`, a DATA line per title) takes on every disc
/// of a set made from `items`, with a little to spare: what `layout` must reserve.
pub fn floppy_menu_sectors(items: &[(&Title, &Conversion)], series_name: &str) -> usize {
    let probe = layout(items, 0);
    let mut entries: Vec<MenuEntry> = probe.iter().map(MenuEntry::from).collect();
    for e in &mut entries {
        e.disc = 999; // as many digits as a disc number can have
    }
    let menu = menu_program(&entries, 999, series_name, Medium::Floppies);
    sectors(menu.len()) + 2
}

/// Lay the titles out for a card (disc 0 is the menu): packed several to a disc, each in
/// a directory of its own, the biggest first and each on the first disc with room for its
/// files (and `SEQ`), sectors and a free directory letter. A card holds 510 discs, far
/// fewer than the titles of the whole collection, so one disc each is not an option.
/// The result is in the order of `items`.
pub fn layout_card<'a>(items: &[(&'a Title, &'a Conversion)]) -> Vec<Placed<'a>> {
    // Per disc: files used, sectors used, directory letters used.
    let mut discs: Vec<(usize, usize, usize)> = Vec::new();
    let need = |c: &Conversion| -> (usize, usize) {
        let data: usize = c.files.iter().map(|f| sectors(f.data.len())).sum();
        (c.files.len() + 1, data + sectors(seq_text(c).len()).max(1))
    };
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(need(items[i].1).1));
    let mut at = vec![(1usize, 'A'); items.len()];
    for i in order {
        let (files, sectors) = need(items[i].1);
        let slot = discs.iter().position(|&(f, s, l)| {
            f + files <= FILES_PER_DISC + 1 && s + sectors <= SECTORS_PER_DISC && l < LETTERS.len()
        });
        let n = slot.unwrap_or_else(|| {
            discs.push((0, 0, 0));
            discs.len() - 1
        });
        let d = &mut discs[n];
        at[i] = (n + 1, LETTERS.as_bytes()[d.2] as char);
        *d = (d.0 + files, d.1 + sectors, d.2 + 1);
    }
    items
        .iter()
        .zip(at)
        .map(|((title, conversion), (disc, directory))| Placed {
            title,
            conversion,
            disc,
            directory,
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
    pub publisher: String,
    pub image: Vec<u8>,
}

/// Build the MMB for a card: the menu on disc 0, then the packed discs of tape titles
/// (see [`layout_card`]), then a disc for every extra disc image.
pub fn build_mmb(
    placed: &[Placed],
    extras: &[ExtraDisc],
    series_name: &str,
) -> Result<Mmb, String> {
    let packed = placed.iter().map(|p| p.disc).max().unwrap_or(0);
    if packed + extras.len() >= mmb::MAX_DISCS {
        return Err(format!(
            "{} discs do not fit on a card (the MMB holds {})",
            packed + extras.len(),
            mmb::MAX_DISCS - 1
        ));
    }
    let mut entries: Vec<MenuEntry> = placed.iter().map(MenuEntry::from).collect();
    for (i, d) in extras.iter().enumerate() {
        entries.push(MenuEntry {
            title: d.title.clone(),
            year: d.year.clone(),
            publisher: d.publisher.clone(),
            size_kb: d.image.len().div_ceil(1024),
            source: 'D',
            disc: packed + 1 + i,
            directory: "$".into(),
            kind: "B",
            file: String::new(),
        });
    }
    let data = menu_data(&entries);
    let mut card = Mmb::new();
    let mut menu = DiskImage::blank_80_track(1);
    let text = card_menu_program(entries.len(), series_name);
    menu.add_file("!BOOT", 0xFFFF_FFFF, 0xFFFF_FFFF, text.as_bytes())?;
    // `*MENU` runs this tiny program, which does `*EXEC !BOOT` (an unrecognised
    // star command is tried as a file in the library, which is this disc).
    menu.add_file("MENU", MENU_LOAD, MENU_LOAD, &menu_command())?;
    menu.add_file("TITLES", 0, 0, &data.titles)?;
    menu.add_file("BYPUB", 0, 0, &data.by_publisher)?;
    menu.add_file("BYYEAR", 0, 0, &data.by_year)?;
    menu.set_title("MENU");
    menu.set_boot_option(3);
    card.set_disc(0, "MENU", &menu, mmb::READ_WRITE)?;
    for n in 1..=packed {
        let mut disc = DiskImage::blank_80_track(1);
        for p in placed.iter().filter(|p| p.disc == n) {
            add_title(&mut disc, p.directory, p.conversion)?;
        }
        let name = format!("PACK{n}");
        disc.set_title(&name);
        card.set_disc(n, &name, &disc, mmb::READ_WRITE)?;
    }
    for (i, d) in extras.iter().enumerate() {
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
        let name: String = d.title.chars().take(12).collect();
        card.set_disc(packed + 1 + i, &name, &disc, mmb::READ_WRITE)?;
    }
    Ok(card)
}

/// Put a title's files (and its `SEQ`) on `disc` in directory `directory`.
pub fn add_title(
    disc: &mut DiskImage,
    directory: char,
    conversion: &Conversion,
) -> Result<(), String> {
    for f in &conversion.files {
        disc.add_file_in(directory, &f.name, f.load_address, f.exec_address, &f.data)?;
    }
    add_seq(disc, directory, conversion)
}

/// The bytes of a record in the `TITLES` file.
pub const RECORD: usize = 80;

/// Text for a fixed-width field: printable ASCII only, cut to `width`.
fn field(text: &str, width: usize) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .take(width)
        .collect()
}

/// One record; fields end in a carriage return so BASIC reads each with `$address`.
/// Offsets: title 0, year 29, publisher 34, size 47, how to start 52.
fn record(e: &MenuEntry) -> Vec<u8> {
    let mut r = vec![b' '; RECORD];
    let mut put = |at: usize, text: String| {
        r[at..at + text.len()].copy_from_slice(text.as_bytes());
        r[at + text.len()] = 0x0D;
    };
    put(0, field(&e.title, 28));
    put(29, field(&e.year, 4));
    put(34, field(&e.publisher, 12));
    put(47, format!("{}K", e.size_kb.min(999)));
    put(
        52,
        format!(
            "{}{}{:03}{}{}",
            e.source,
            e.kind,
            e.disc,
            e.directory,
            field(&e.file, 7)
        ),
    );
    r
}

/// The menu's data files: `TITLES` (records in title order) and, for the other orders,
/// the record numbers in four decimal digits each.
pub struct MenuData {
    pub titles: Vec<u8>,
    pub by_publisher: Vec<u8>,
    pub by_year: Vec<u8>,
}

pub fn menu_data(entries: &[MenuEntry]) -> MenuData {
    let mut sorted: Vec<&MenuEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| e.title.to_lowercase());
    let titles = sorted.iter().flat_map(|e| record(e)).collect();
    let index = |key: &dyn Fn(&MenuEntry) -> String| -> Vec<u8> {
        let mut by: Vec<usize> = (0..sorted.len()).collect();
        by.sort_by_key(|&i| {
            (
                key(sorted[i]).to_lowercase(),
                sorted[i].title.to_lowercase(),
            )
        });
        by.iter()
            .flat_map(|i| format!("{i:04}").into_bytes())
            .collect()
    };
    MenuData {
        titles,
        by_publisher: index(&|e| e.publisher.clone()),
        by_year: index(&|e| e.year.clone()),
    }
}

/// The card's menu: a BASIC program, typed in by `*EXEC !BOOT`. It shows 20 titles a page
/// read from `TITLES` (and the index files) with `OSGBPB`, so any number of titles fits.
/// UP and DOWN move, LEFT and RIGHT turn pages, `C` changes the column shown (publisher,
/// year, size, tape or disc), `S` changes the order, RETURN starts the title.
pub fn card_menu_program(count: usize, name: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut add = |line: &str| lines.push(line.to_string());
    add("NEW");
    add("5*FX4,1");
    add("10MODE 6:ON ERROR GOTO 900");
    add("15?&FC9D=0:?&FC9F=0");
    add(&format!("20N%={count}:NAME$={}", quoted(name)));
    add("30DIM B% 96,BLK% 16,T$(19),Y$(19),P$(19),Z$(19),M$(19),O$(2),C$(3)");
    add("32O$(0)=\"title\":O$(1)=\"publisher\":O$(2)=\"year\"");
    add("34C$(0)=\"PUBLISHER\":C$(1)=\"YEAR\":C$(2)=\"SIZE\":C$(3)=\"MEDIUM\"");
    add("40FH%=OPENIN(\"TITLES\"):PH%=OPENIN(\"BYPUB\"):YH%=OPENIN(\"BYYEAR\")");
    add("50O%=0:C%=0:S%=0:PG%=-1");
    add("60PROCall");
    add("100REPEAT:G%=GET");
    add("110IF G%=139 AND S%>0 THEN S%=S%-1:PROCmove");
    add("120IF G%=138 AND S%<N%-1 THEN S%=S%+1:PROCmove");
    add("130IF G%=137 AND S%+20<N% THEN S%=S%+20:PROCmove");
    add("140IF G%=136 AND S%>=20 THEN S%=S%-20:PROCmove");
    add("150IF G%=67 OR G%=99 THEN C%=(C%+1) MOD 4:PROCall");
    add("160IF G%=83 OR G%=115 THEN O%=(O%+1) MOD 3:S%=0:PG%=-1:PROCall");
    add("170IF G%=13 THEN PROCgo");
    add("180UNTIL FALSE");
    add("900*FX4,0");
    add("905MODE 6:REPORT:PRINT\" at line \";ERL:END");
    add("1000DEF PROCall");
    add("1010CLS:VDU 23,1,0;0;0;0;");
    add("1020PRINT TAB(0,0);NAME$;\" by \";O$(O%);\" \";N%;\" titles\"");
    add("1030IF PG%<>S% DIV 20 THEN PROCpage");
    add("1040PRINT TAB(0,1);\"  TITLE\";TAB(29,1);C$(C%)");
    add("1050FOR I%=0 TO 19:PROCline(I%):NEXT");
    add("1060PRINT TAB(0,23);\"C:column S:order RET:run\";");
    add("1070ENDPROC");
    add("1100DEF PROCmove");
    add("1110IF PG%<>S% DIV 20 THEN PROCall ELSE PROCline(PV%):PROCline(S% MOD 20)");
    add("1120ENDPROC");
    add("1200DEF PROCline(I%)");
    add("1210IF PG%*20+I%=S% THEN PV%=I%");
    add("1220PRINT TAB(0,I%+2);");
    add("1230IF T$(I%)=\"\" THEN PRINT SPC(39);:ENDPROC");
    add("1240IF PG%*20+I%=S% THEN PRINT \">\"; ELSE PRINT \" \";");
    add("1250PRINT LEFT$(T$(I%)+STRING$(27,\" \"),27);\" \";FNcol(I%);");
    add("1260ENDPROC");
    add("1300DEF FNcol(I%)");
    add("1310LOCAL X$");
    add("1320IF C%=0 THEN X$=P$(I%)");
    add("1330IF C%=1 THEN X$=Y$(I%)");
    add("1340IF C%=2 THEN X$=Z$(I%)");
    add("1350IF C%=3 THEN X$=\"tape\"");
    add("1355IF C%=3 AND LEFT$(M$(I%),1)=\"D\" THEN X$=\"disc\"");
    add("1360=LEFT$(X$+\"            \",12)");
    add("1400DEF PROCpage");
    add("1410PG%=S% DIV 20");
    add("1420FOR I%=0 TO 19:J%=PG%*20+I%:T$(I%)=\"\":IF J%<N% THEN PROCrec(I%,J%)");
    add("1430NEXT:ENDPROC");
    add("1500DEF PROCrec(I%,J%)");
    add("1510R%=J%:IF O%>0 THEN R%=FNidx(J%)");
    add(&format!("1520PROCread(FH%,R%*{RECORD},{RECORD})"));
    add("1530T$(I%)=$B%:Y$(I%)=$(B%+29):P$(I%)=$(B%+34):Z$(I%)=$(B%+47):M$(I%)=$(B%+52)");
    add("1540ENDPROC");
    add("1600DEF FNidx(J%)");
    add("1610H%=PH%:IF O%=2 THEN H%=YH%");
    add("1620PROCread(H%,J%*4,4):B%?4=13");
    add("1630=VAL($B%)");
    // OSGBPB 3: read bytes from a given place in the file.
    add("1700DEF PROCread(H%,P%,L%)");
    add("1710?BLK%=H%:!(BLK%+1)=B%:!(BLK%+5)=L%:!(BLK%+9)=P%");
    add("1720A%=3:X%=BLK% MOD 256:Y%=BLK% DIV 256:CALL &FFD1");
    add("1730ENDPROC");
    // Start the title: mount its disc, tell the emulator which title it is, run it.
    add("1800DEF PROCgo");
    add("1820R%=S%:IF O%>0 THEN R%=FNidx(S%)");
    add(&format!(
        "1830PROCread(FH%,R%*{RECORD},{RECORD}):M$=$(B%+52)"
    ));
    add("1840K$=MID$(M$,2,1):DN%=VAL(MID$(M$,3,3)):DR$=MID$(M$,6,1):FL$=MID$(M$,7)");
    add("1850*FX4,0");
    add("1860OSCLI(\"DIN 0 \"+STR$(DN%))");
    add("1870IF K$=\"B\" THEN OSCLI(\"DBOOT \"+STR$(DN%)):END");
    add("1880?&FC9E=ASC(DR$):?&FC9D=DN% DIV 256:?&FC9F=DN% MOD 256");
    add("1890OSCLI(\"DIR \"+DR$)");
    add("1892IF K$=\"T\" THEN OSCLI(\"TAPE\"):CHAIN \"\"");
    add("1893IF K$=\"U\" THEN OSCLI(\"TAPE\"):OSCLI(\"RUN \"\"\"\"\")");
    add("1895IF K$=\"C\" THEN CHAIN FL$ ELSE OSCLI(\"RUN \"+FL$)");
    add("1899ENDPROC");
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
            tape_backed: false,
        }
    }

    fn conversion(files: usize, bytes: usize, kind: StartKind) -> Conversion {
        Conversion {
            tape_names: vec![],
            spares: vec![],
            blocks: vec![],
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
    fn a_card_has_the_menu_on_disc_zero_then_packed_discs_then_disc_images() {
        let (a, b) = (title("ARCADIANS"), title("PLANETOID"));
        let (ca, cb) = (
            conversion(2, 300, StartKind::Chain),
            conversion(1, 3000, StartKind::Run),
        );
        let placed = layout_card(&[(&a, &ca), (&b, &cb)]);
        assert_eq!(
            placed.iter().map(|p| p.disc).collect::<Vec<_>>(),
            [1, 1],
            "packed together"
        );
        assert_ne!(placed[0].directory, placed[1].directory);
        let mut elite = DiskImage::blank_80_track(1);
        elite.add_file("X", 0, 0, b"1").unwrap();
        let extras = [ExtraDisc {
            title: "Elite".into(),
            year: "1984".into(),
            publisher: "Acornsoft".into(),
            image: elite.to_bytes().to_vec(),
        }];
        let card = build_mmb(&placed, &extras, "ELECTRON").unwrap();
        assert_eq!(card.formatted_discs(), 3, "menu, one packed disc, Elite");
        assert_eq!(
            (card.name(0), card.name(1), card.name(2)),
            ("MENU".into(), "PACK1".into(), "Elite".into())
        );
        let menu = card.disc(0).unwrap();
        let names: Vec<String> = menu.catalogue().into_iter().map(|f| f.name).collect();
        for n in ["!BOOT", "MENU", "TITLES", "BYPUB", "BYYEAR"] {
            assert!(names.contains(&n.to_string()), "{n}: {names:?}");
        }
        assert_eq!(menu.read_file("TITLES").unwrap().len(), 3 * RECORD);
        let pack = card.disc(1).unwrap();
        assert!(pack.read_file_in(placed[0].directory, "F0").is_some());
        assert!(pack.read_file_in(placed[1].directory, "F0").is_some());
    }

    #[test]
    fn titles_are_packed_by_files_sectors_and_letters() {
        let t = title("X");
        let tiny = conversion(0, 0, StartKind::Run);
        let items: Vec<_> = (0..30).map(|_| (&t, &tiny)).collect();
        let placed = layout_card(&items);
        assert_eq!(placed.iter().filter(|p| p.disc == 1).count(), 26, "letters");
        let small = conversion(2, 1000, StartKind::Run);
        let items: Vec<_> = (0..30).map(|_| (&t, &small)).collect();
        let discs = layout_card(&items).iter().map(|p| p.disc).max().unwrap();
        assert_eq!(discs, 3, "ten titles of three files to a disc");
        let big = conversion(1, 150_000, StartKind::Run);
        let items = [(&t, &big), (&t, &big)];
        assert_eq!(layout_card(&items).iter().map(|p| p.disc).max(), Some(2));
    }

    #[test]
    fn the_data_has_a_record_per_title_and_the_indexes_give_other_orders() {
        let entry = |t: &str, p: &str, y: &str| MenuEntry {
            title: t.into(),
            year: y.into(),
            publisher: p.into(),
            size_kb: 21,
            source: 'T',
            disc: 7,
            directory: "C".into(),
            kind: "C",
            file: "ARCADIA".into(),
        };
        let d = menu_data(&[
            entry("Zap", "Beta", "1985"),
            entry("Apple", "Zeta", "1983"),
            entry("Mango", "Alpha", "1984"),
        ]);
        assert_eq!(d.titles.len(), 3 * RECORD);
        let at = |from: usize| {
            let end = d.titles[from..].iter().position(|&b| b == 0x0D).unwrap();
            String::from_utf8_lossy(&d.titles[from..from + end]).to_string()
        };
        assert_eq!(
            (at(0), at(RECORD), at(2 * RECORD)),
            ("Apple".into(), "Mango".into(), "Zap".into())
        );
        assert_eq!(
            (at(29), at(34), at(47), at(52)),
            (
                "1983".into(),
                "Zeta".into(),
                "21K".into(),
                "TC007CARCADIA".into()
            )
        );
        assert_eq!(String::from_utf8_lossy(&d.by_publisher), "000100020000");
        assert_eq!(String::from_utf8_lossy(&d.by_year), "000000010002");
        // Odd text is cut and made printable.
        let odd = record(&entry("A very very long title indeed \u{e9}", "P", "1"));
        assert_eq!(odd.len(), RECORD);
        assert_eq!(odd[28], 0x0D);
        assert!(odd.iter().all(|&b| b == 0x0D || (32..127).contains(&b)));
    }

    #[test]
    fn the_card_menu_reads_pages_and_selects_the_title_and_its_directory() {
        let text = card_menu_program(1500, "ELECTRON");
        assert!(text.starts_with("NEW\r") && text.ends_with("RUN\r"));
        assert!(text.contains("20N%=1500:NAME$=\"ELECTRON\"\r"));
        assert!(!text.contains('\n'));
        for needed in [
            "DIN 0 ",
            "DBOOT",
            "?&FC9E=ASC(DR$)",
            "?&FC9D=DN% DIV 256",
            "?&FC9F=DN% MOD 256",
            "CALL &FFD1",
            "\"PUBLISHER\"",
            "\"MEDIUM\"",
        ] {
            assert!(text.contains(needed), "{needed}");
        }
        assert!(text.split('\r').all(|l| l.len() < 250));
    }

    #[test]
    fn too_many_discs_for_a_card_are_refused() {
        let t = title("X");
        let c = conversion(1, 150_000, StartKind::Run); // a disc each
        let items: Vec<_> = (0..511).map(|_| (&t, &c)).collect();
        assert!(build_mmb(&layout_card(&items), &[], "X").is_err());
        let items: Vec<_> = (0..300).map(|_| (&t, &c)).collect();
        assert!(build_mmb(&layout_card(&items), &[], "X").is_ok());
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

    #[test]
    fn a_tape_backed_title_has_a_seq_that_says_so_and_a_menu_entry_that_plays_the_tape() {
        let mut c = conversion(1, 1000, StartKind::TapeChain);
        c.files[0].name = "TAPE".into();
        assert_eq!(seq_text(&c), "#tape\n");
        let t = title("ELITE");
        let p = Placed {
            title: &t,
            conversion: &c,
            disc: 1,
            directory: 'A',
        };
        assert_eq!(MenuEntry::from(&p).kind, "T");
        c.start = Some(Start {
            kind: StartKind::TapeRun,
            file: String::new(),
        });
        let p = Placed {
            title: &t,
            conversion: &c,
            disc: 1,
            directory: 'A',
        };
        assert_eq!(MenuEntry::from(&p).kind, "U");
        let menu = card_menu_program(1, "X");
        assert!(
            menu.contains("IF K$=\"T\" THEN OSCLI(\"TAPE\"):CHAIN \"\""),
            "{menu}"
        );
        assert!(
            menu.contains("IF K$=\"U\" THEN OSCLI(\"TAPE\"):OSCLI(\"RUN \"\"\"\"\")"),
            "{menu}"
        );
    }

    #[test]
    fn the_card_layout_counts_the_sectors_a_long_seq_takes() {
        // 24 files with long names: the SEQ file is several sectors, not one.
        let mut c = conversion(24, 10, StartKind::Run);
        c.tape_names = (0..24).map(|i| format!("A LONG TAPE NAME {i}")).collect();
        let seq = seq_text(&c).len();
        assert!(seq > 512, "{seq}");
        // A plain title of 772 sectors leaves 26 of the 798: room for this one's 24 files and
        // a one-sector SEQ, but not for its real SEQ.
        let titles = [title("A"), title("B")];
        let filler = conversion(1, 772 * 256, StartKind::Run);
        let items = [(&titles[0], &filler), (&titles[1], &c)];
        let placed = layout_card(&items);
        assert_ne!(placed[0].disc, placed[1].disc);
        for n in 1..=2 {
            let mut disc = DiskImage::blank_80_track(1);
            for p in placed.iter().filter(|p| p.disc == n) {
                add_title(&mut disc, p.directory, p.conversion).unwrap();
            }
        }
    }
}
