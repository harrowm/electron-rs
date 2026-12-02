//! Taking a title off a tape image and working out how to start it from a disc.
//!
//! A tape holds a series of files in blocks; the first is loaded by typing
//! `CHAIN ""` (a BASIC loader) or `*RUN ""`, and it loads the rest, often by
//! asking the tape system for "the next file" with a blank name. A disc needs
//! every file to have a name of up to seven characters, so files are renamed
//! where they must be; whether the result still starts is for [`super::verify`]
//! to find out by running it.

use crate::machine::tape::{TapeFileData, TapeImage};
use serde::{Deserialize, Serialize};

/// A file ready to go on a disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscFile {
    pub name: String,
    pub load_address: u32,
    pub exec_address: u32,
    pub data: Vec<u8>,
}

/// How to start a title from a disc.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// `chain` for a BASIC program, `run` for machine code.
    pub kind: StartKind,
    /// The file to start, as it is named on the disc.
    pub file: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartKind {
    Chain,
    Run,
    /// The title is the tape itself, played into the emulator's cassette deck (see
    /// [`tape_backed`]): `*TAPE`, then `CHAIN ""`.
    TapeChain,
    /// As `TapeChain`, then `*RUN ""`.
    TapeRun,
}

impl Start {
    /// The line to type (the menu does the same with `OSCLI` and `CHAIN`).
    pub fn command(&self) -> String {
        match self.kind {
            StartKind::Chain => format!("CHAIN \"{}\"", self.file),
            StartKind::Run => format!("*RUN {}", self.file),
            StartKind::TapeChain => "CHAIN \"\"".to_string(),
            StartKind::TapeRun => "*RUN \"\"".to_string(),
        }
    }

    /// A line to type before [`command`](Self::command): a tape-backed title selects the
    /// cassette filing system first.
    pub fn preface(&self) -> Option<&'static str> {
        self.is_tape().then_some("*TAPE")
    }

    /// Is the title played from a tape held on the card?
    pub fn is_tape(&self) -> bool {
        matches!(self.kind, StartKind::TapeChain | StartKind::TapeRun)
    }
}

/// The result of [`convert`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub files: Vec<DiscFile>,
    /// The files' names on the tape, in the same order as `files`.
    pub tape_names: Vec<String>,
    /// The spare header bytes of each file's last tape block (see
    /// [`TapeFileData::spare`]), in the same order as `files`; empty when not known.
    pub spares: Vec<[u8; 4]>,
    /// The last block's number, length and flags of each file's tape header (see
    /// [`TapeFileData::last_block`]), in the same order as `files`; empty when not known.
    pub blocks: Vec<[u8; 5]>,
    pub start: Option<Start>,
    /// Anything that makes it unlikely to work from a disc, in words.
    pub problems: Vec<String>,
}

/// The name of the disc file that holds a tape-backed title's tape (a UEF file).
pub const TAPE_FILE: &str = "TAPE";

/// A title kept as its tape. Some tapes cannot be turned into disc files: Elite's loader
/// reads 76 one-block files by name with the cassette OS itself, under interrupts, and
/// never asks the filing system for them. The card keeps the tape (as a UEF file, the one
/// file on the title's disc, with a `#tape` line in `SEQ`) and the emulator plays it into
/// its cassette deck when the title is selected; the title then starts as it does from
/// the tape (`*TAPE`, `CHAIN ""` or `*RUN ""`).
pub fn tape_backed(files: &[TapeFileData], uef: Vec<u8>) -> Conversion {
    let real = files
        .iter()
        .find(|f| !(f.data.is_empty() && f.load_address == 0xFFFF_FFFF));
    let kind = match real {
        Some(f) if is_basic(&f.data) => StartKind::TapeChain,
        _ => StartKind::TapeRun,
    };
    Conversion {
        files: vec![DiscFile {
            name: TAPE_FILE.to_string(),
            load_address: 0,
            exec_address: 0,
            data: uef,
        }],
        tape_names: vec![TAPE_FILE.to_string()],
        spares: Vec::new(),
        blocks: Vec::new(),
        start: Some(Start {
            kind,
            file: String::new(),
        }),
        problems: Vec::new(),
    }
}

/// Convert a tape: to disc files, or, if `backed`, to a tape-backed title.
pub fn convert_tape(tape: &TapeImage, backed: bool) -> Conversion {
    let files = tape.files();
    if backed {
        tape_backed(&files, tape.to_uef())
    } else {
        convert(&files)
    }
}

/// The most files one title may have: a disc catalogue holds 31, and the menu
/// needs a few.
pub const MAX_FILES: usize = 24;

/// Does this look like a BBC BASIC program? A program is a series of lines, each
/// `CR`, a two-byte line number (high byte first, below `&80`) and a length
/// (at least 4), ending `CR`, `&FF`; some tapes leave the ending off.
pub fn is_basic(data: &[u8]) -> bool {
    data.len() >= 5 && data[0] == 0x0D && data[1] < 0x80 && data[3] >= 4
}

/// A DFS-safe name: seven characters of the printable ASCII that DFS allows. A
/// tape file with no printable name (a carriage return is common) is `PART<n>`.
fn disc_name(tape_name: &str, index: usize, taken: &[String]) -> String {
    let mut name: String = tape_name
        .chars()
        .map(|c| c.to_ascii_uppercase())
        // Only what the keyboard can type, so that a name can be typed in a command.
        .filter(|&c| {
            crate::machine::keyboard::key_for_char(c).is_some()
                && c.is_ascii_graphic()
                && !matches!(c, '.' | ':' | '"' | '#' | '*' | '|' | '$')
        })
        .take(7)
        .collect::<String>();
    if name.is_empty() {
        name = format!("PART{index}");
    }
    let base = name.clone();
    let mut n = 1;
    while taken.contains(&name) {
        let suffix = n.to_string();
        n += 1;
        name = format!("{}{suffix}", &base[..base.len().min(7 - suffix.len())]);
    }
    name
}

/// A BASIC program that a tape holds as several files (the last-block flag set partway
/// through, as a protection or by a saving utility): a piece that does not end the
/// program (no `0D FF`) followed by one that does not start a line (no leading `0D`)
/// with the same addresses is the same program, so the pieces are joined.
fn join_pieces<'a>(files: impl Iterator<Item = &'a TapeFileData>) -> Vec<TapeFileData> {
    let mut out: Vec<TapeFileData> = Vec::new();
    for f in files {
        match out.last_mut() {
            Some(last)
                if last.name.trim_start_matches('*') == f.name.trim_start_matches('*')
                    && last.load_address == f.load_address
                    && last.exec_address == f.exec_address
                    && is_basic(&last.data)
                    && !last.data.ends_with(&[0x0D, 0xFF])
                    && f.data.first().is_some_and(|&b| b != 0x0D) =>
            {
                last.data.extend_from_slice(&f.data);
                last.blocks += f.blocks;
                last.spare = f.spare;
                last.last_block = f.last_block;
                last.complete = f.complete;
            }
            _ => out.push(f.clone()),
        }
    }
    out
}

/// A load or execution address as a disc can keep it. The tape OS uses the low 16 bits
/// of an address on a machine with no second processor, so a copy-protected tape may
/// put junk in the high bits (`&19850580`); a disc catalogue keeps 18 bits, and MMFS
/// takes anything above `&FFFF` but `&FFFFxxxx` for a second processor's address.
/// So: below `&10000` as it is, anything else as `&FFFF` and the low 16 bits.
fn disc_address(address: u32) -> u32 {
    if address < 0x1_0000 {
        address
    } else {
        0xFFFF_0000 | (address & 0xFFFF)
    }
}

/// Convert the files read off a tape.
pub fn convert(files: &[TapeFileData]) -> Conversion {
    let mut problems = Vec::new();
    // Files with no data and no real addresses (version markers some tapes
    // end with) are not programs.
    let real: Vec<TapeFileData> = join_pieces(
        files
            .iter()
            .filter(|f| !(f.data.is_empty() && f.load_address == 0xFFFF_FFFF)),
    );
    if real.is_empty() {
        return Conversion {
            files: Vec::new(),
            tape_names: Vec::new(),
            spares: Vec::new(),
            blocks: Vec::new(),
            start: None,
            problems: vec!["no standard files on the tape (a custom loader?)".into()],
        };
    }
    if real.len() > MAX_FILES {
        problems.push(format!(
            "{} files on the tape: too many for a disc (the tape is read block by block, as a custom loader)",
            real.len()
        ));
    }
    let mut out: Vec<DiscFile> = Vec::new();
    for (i, f) in real.iter().take(MAX_FILES).enumerate() {
        if !f.complete {
            problems.push(format!("file {:?} is cut short on the tape", f.name));
        }
        let taken: Vec<String> = out.iter().map(|d| d.name.clone()).collect();
        let name = disc_name(&f.name, i + 1, &taken);
        if name != f.name.to_ascii_uppercase() {
            problems.push(format!(
                "tape name {:?} had to become {name} on the disc",
                f.name
            ));
        }
        if !is_basic(&f.data) && f.load_address & 0xFFFF < 0x1D00 && f.load_address != 0xFFFF_FFFF {
            problems.push(format!(
                "{name} loads at &{:04X}, below where DFS leaves memory free (&1D00)",
                f.load_address & 0xFFFF
            ));
        }
        out.push(DiscFile {
            name,
            load_address: disc_address(f.load_address),
            exec_address: disc_address(f.exec_address),
            data: f.data.clone(),
        });
    }
    let first = &out[0];
    let start = Start {
        kind: if is_basic(&first.data) {
            StartKind::Chain
        } else {
            StartKind::Run
        },
        file: first.name.clone(),
    };
    let tape_names = real
        .iter()
        .take(MAX_FILES)
        .map(|f| f.name.clone())
        .collect();
    let spares = real.iter().take(MAX_FILES).map(|f| f.spare).collect();
    let blocks = real.iter().take(MAX_FILES).map(|f| f.last_block).collect();
    Conversion {
        files: out,
        tape_names,
        spares,
        blocks,
        start: Some(start),
        problems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, load: u32, data: &[u8], complete: bool) -> TapeFileData {
        TapeFileData {
            name: name.to_string(),
            load_address: load,
            exec_address: load,
            data: data.to_vec(),
            blocks: 1,
            spare: [0; 4],
            last_block: [0; 5],
            complete,
        }
    }

    const BASIC: &[u8] = &[0x0D, 0x00, 0x0A, 0x05, 0xF4, 0x0D, 0xFF];

    #[test]
    fn junk_in_the_high_bits_of_an_address_is_made_one_a_disc_can_keep() {
        assert_eq!(disc_address(0x0E00), 0x0E00);
        assert_eq!(disc_address(0xFFFF_0E00), 0xFFFF_0E00);
        assert_eq!(disc_address(0x1985_0580), 0xFFFF_0580);
        assert_eq!(disc_address(0xFEDC_BA98), 0xFFFF_BA98);
        let mut f = file("BEA2", 0x1985_0580, &[1, 2, 3], true);
        f.exec_address = 0xBBC3_BBC4;
        let c = convert(&[f]);
        assert_eq!(
            (c.files[0].load_address, c.files[0].exec_address),
            (0xFFFF_0580, 0xFFFF_BBC4)
        );
    }

    #[test]
    fn a_basic_program_split_across_tape_files_is_joined() {
        let basic = |name: &str, data: &[u8]| {
            let mut f = file(name, 0xFFFF_0E00, data, true);
            f.exec_address = 0xFFFF_801F;
            f
        };
        let tape = [
            basic("BCKG", &[0x0D, 0x00, 0x0A, 0x05, b'A', 0x0D, 0x05]),
            basic("*BCKG", b"B=1:"),
            basic("BCKG", b"C=2\r\xFF"),
            file("OTHER", 0x2000, &[1, 2, 3], true),
        ];
        let c = convert(&tape);
        assert_eq!(c.files.len(), 2, "three pieces and another file");
        assert_eq!(c.files[0].data.len(), 7 + 4 + 5);
        assert!(c.files[0].data.ends_with(&[0x0D, 0xFF]));
        assert_eq!(c.tape_names, ["BCKG", "OTHER"]);
        // Whole programs that follow one another are not joined.
        let two = [
            basic("A", &[0x0D, 0x00, 0x0A, 0x04, b'A', 0x0D, 0xFF]),
            basic("B", &[0x0D, 0x00, 0x0A, 0x04, b'B', 0x0D, 0xFF]),
        ];
        assert_eq!(convert(&two).files.len(), 2);
    }

    #[test]
    fn basic_programs_are_recognised_by_their_shape() {
        assert!(is_basic(BASIC));
        assert!(is_basic(&BASIC[..5]), "with the ending cut off");
        assert!(
            !is_basic(&[0x0D, 0x90, 0x00, 0x20, 0x00]),
            "not a line number"
        );
        assert!(!is_basic(&[0xA9, 0x00, 0x60]));
        assert!(!is_basic(&[]));
    }

    #[test]
    fn a_basic_loader_is_chained_and_machine_code_is_run() {
        let c = convert(&[
            file("LOADER", 0x1900, BASIC, true),
            file("CODE", 0x2000, &[0xA9, 1, 0x60], true),
        ]);
        assert_eq!(c.files.len(), 2);
        let start = c.start.unwrap();
        assert_eq!(start.command(), "CHAIN \"LOADER\"");
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        let c = convert(&[file("GAME", 0x2000, &[0xA9, 1, 0x60], true)]);
        assert_eq!(c.start.unwrap().command(), "*RUN GAME");
    }

    #[test]
    fn long_blank_and_repeated_names_become_disc_names() {
        let c = convert(&[
            file("LONGERNAME", 0x1900, BASIC, true),
            file("\r", 0x2000, &[1], true),
            file("LONGERNAME", 0x2000, &[2], true),
            file("A.B*C", 0x2000, &[3], true),
        ]);
        let names: Vec<&str> = c.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["LONGERN", "PART2", "LONGER1", "ABC"]);
        assert_eq!(
            c.problems
                .iter()
                .filter(|p| p.contains("had to become"))
                .count(),
            4
        );
    }

    #[test]
    fn trouble_is_reported_not_hidden() {
        let c = convert(&[file("LOW", 0x0E00, &[0xA9, 1], false)]);
        assert!(c.problems.iter().any(|p| p.contains("cut short")));
        assert!(c.problems.iter().any(|p| p.contains("below")));
        let many: Vec<_> = (0..40)
            .map(|i| file(&format!("F{i}"), 0x2000, &[1], true))
            .collect();
        let c = convert(&many);
        assert_eq!(c.files.len(), MAX_FILES);
        assert!(c.problems.iter().any(|p| p.contains("too many")));
    }

    #[test]
    fn a_tape_with_nothing_on_it_cannot_be_converted() {
        let marker = TapeFileData {
            name: "V1".into(),
            load_address: 0xFFFF_FFFF,
            exec_address: 0xFFFF_FFFF,
            data: vec![],
            blocks: 1,
            spare: [0; 4],
            last_block: [0; 5],
            complete: true,
        };
        let c = convert(&[marker]);
        assert!(c.files.is_empty() && c.start.is_none());
        assert!(!c.problems.is_empty());
        let c = convert(&[]);
        assert!(c.start.is_none());
    }

    #[test]
    fn a_tape_backed_title_is_one_file_that_holds_the_tape_and_starts_from_the_deck() {
        let basic = file(
            "LOADER",
            0x1900,
            &[0x0D, 0x00, 0x0A, 0x04, 0xF1, 0x0D, 0xFF],
            true,
        );
        let code = file("CODE", 0x2000, &[0xEA, 0x60], true);
        let c = tape_backed(&[basic.clone(), code.clone()], vec![1, 2, 3]);
        assert_eq!(c.files.len(), 1);
        assert_eq!(
            (c.files[0].name.as_str(), c.files[0].data.as_slice()),
            ("TAPE", &[1u8, 2, 3][..])
        );
        let start = c.start.unwrap();
        assert_eq!(start.kind, StartKind::TapeChain);
        assert_eq!(
            (start.preface(), start.command().as_str()),
            (Some("*TAPE"), "CHAIN \"\"")
        );
        assert!(start.is_tape());
        // A tape that starts with machine code is run.
        let start = tape_backed(&[code], vec![]).start.unwrap();
        assert_eq!(start.kind, StartKind::TapeRun);
        assert_eq!(start.command(), "*RUN \"\"");
        // The other kinds need no `*TAPE`.
        let plain = Start {
            kind: StartKind::Run,
            file: "G".into(),
        };
        assert_eq!((plain.preface(), plain.is_tape()), (None, false));
    }
}
