//! The tape-on-disc shim.
//!
//! A tape loader is written for a tape: it asks for "the next file" with no name
//! (`CHAIN ""`, `*/`, a bare `*RUN` or `*LOAD`), for files by the names they
//! have on the tape, and sometimes tells the machine to use the tape filing system
//! (`*TAPE`). A disc has no "next file", and the disc names are not always the tape
//! names (seven characters at most, and a tape file may be named with a
//! carriage return). This shim stands between the program and the filing system
//! and answers as a tape would: it keeps the title's files in tape order and a
//! position in them, turns a nameless request into the next file's disc name and
//! a tape name into its disc name, and turns `*TAPE` into `*DISC`. Nothing in the
//! game's files is changed.
//!
//! It lives in the emulator: [`Electron`](super::Electron) calls it just before
//! the CPU enters `OSFILE`, `OSFIND` or `OSCLI` while a title is selected (see
//! [`super::electron`]). The title's file list is the `SEQ` file on its disc, one
//! line per file in tape order: the disc name, a tab, the tape name written with
//! `|` and a letter for any control character (a CR is `|M`).

/// One file of the title.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    disc: String,
    tape: String,
    /// The tape name with the spaces at its ends, if it had any.
    padded: Option<String>,
    /// The file's length in bytes (0 if the SEQ file does not say).
    len: usize,
    /// The file's contents, for the loads the shim does itself (see
    /// [`low_load`](TapeShim::low_load)).
    data: Vec<u8>,
    /// Where the file loads and runs (from the disc's catalogue).
    load: u16,
    exec: u16,
    /// The top 16 bits of the two addresses (`&FFFF` for a file saved with `&FFFFxxxx`).
    load_high: u16,
    exec_high: u16,
    /// The spare bytes of the tape header's last block (see [`TapeShim::last_spare`]).
    spare: [u8; 4],
    /// The last tape block's number, length and flags (see [`TapeShim::last_block`]).
    block: [u8; 5],
}

/// Bytes of the OS's extended vector table that are copied (see [`TapeShim::ext_vectors`]).
pub const EXT_VECTOR_BYTES: usize = 0x60;

/// Bytes of the Plus 1 ROM's own state in page `&D` (`&D68` up; see [`TapeShim::plus1_state`]).
pub const PLUS1_STATE_BYTES: usize = 8;
/// Where that state starts.
pub const PLUS1_STATE_AT: usize = 0xD68;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeShim {
    files: Vec<Entry>,
    /// The file last read (`None` before the first).
    cursor: Option<usize>,
    /// The filing-system vectors (`&212` to `&21F`: FILEV, ARGSV, BGETV, BPUTV,
    /// GBPBV, FINDV, FSCV) as they were when the title was selected, with the
    /// disc filing system in charge. A loader may put the tape's back (a routine
    /// that does what `*TAPE` does) and the emulator puts these back before the
    /// next call.
    pub vectors: Option<[u8; 14]>,
    /// The OS's table of what is in each sideways ROM socket (`&2A1` to `&2B0`) when
    /// the title was chosen. A loader may zero it to keep disc ROMs out of the way
    /// of its tape loading; the OS then finds no commands in the disc filing system,
    /// so the emulator puts it back before the next call.
    pub rom_table: Option<[u8; 16]>,
    /// The OS's extended vector table (`&D9D` up): where the OS finds the sideways ROM
    /// and address behind each filing-system vector. A tape program may load code or
    /// data over that page (it is free on a tape machine), so the emulator keeps this
    /// copy, taken when the title was chosen, and does the lookup from it.
    pub ext_vectors: Option<[u8; EXT_VECTOR_BYTES]>,
    /// The Plus 1 ROM keeps its variables and a pointer to its workspace at `&D68` to
    /// `&D6F`, in the same page a tape program may fill with data (Staff of Law puts its
    /// story there, Night World keeps a program there). This is that state, as it was
    /// when the title was chosen and as the ROM has left it since: it is swapped in
    /// while the Plus 1 ROM answers a service call.
    pub plus1_state: Option<[u8; PLUS1_STATE_BYTES]>,
    /// While the Plus 1 ROM runs with its state swapped in: the stack pointer at the
    /// call and the program's own bytes, put back on return.
    pub plus1_swap: Option<(u8, [u8; PLUS1_STATE_BYTES])>,
    /// The disc name a command was just rewritten to: the filing system's own call
    /// for that file (`*LOAD` calls OSFILE) must not be taken for a second request
    /// (with several tape files of one name, the next one would be given).
    pending: Option<String>,
    /// An interrupt being handled: the stack pointer when it was taken, the ROM that was
    /// selected and the time.
    pub irq: Option<(u8, u8, u64)>,
    /// The file the last request was about (taken by [`take_file`](Self::take_file)).
    last_file: Option<usize>,
    /// Waiting out the time a tape would have taken to load a file (see
    /// [`Stall`]).
    pub stall: Option<Stall>,
    /// Set once the shim has done a load into the stack page: from then on it does
    /// every load and run itself (see [`hle_command`](TapeShim::hle_command)).
    pub hle: bool,
}

/// A pause in the CPU, as a tape load's duration, while the machine runs on. Some
/// loaders time the load (an interval timer set before it and an event handler
/// that notes whether the timer went off) and use the result to decrypt what
/// they loaded, so a disc that loads instantly gets garbage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stall {
    /// Where the program was going (`OSFILE`, `OSFIND` or `OSCLI`).
    pub resume: u16,
    /// The machine time (in ticks) at which to go on.
    pub until: u64,
}

/// A tape name as a command spells it: control characters as `|` and a letter.
pub fn render_tape_name(name: &str) -> String {
    name.trim_matches(' ')
        .chars()
        .map(|c| {
            if (c as u32) < 32 {
                format!("|{}", (c as u8 + 64) as char)
            } else {
                c.to_string()
            }
        })
        .collect()
}

impl TapeShim {
    /// Read a `SEQ` file: `DISCNAME<TAB>TAPENAME` per line.
    pub fn parse(seq: &str) -> TapeShim {
        let mut files: Vec<Entry> = seq
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut columns = line.trim_end_matches('\r').split('\t');
                let (disc, tape) = (columns.next()?, columns.next()?);
                let len = columns.next().and_then(|n| n.parse().ok()).unwrap_or(0);
                Some(Entry {
                    disc: disc.to_string(),
                    tape: tape.to_string(),
                    padded: None,
                    len,
                    data: Vec::new(),
                    load: 0,
                    exec: 0,
                    load_high: 0,
                    exec_high: 0,
                    spare: [0; 4],
                    block: [0; 5],
                })
            })
            .collect();
        // `#spare<TAB>DISCNAME<TAB>8 hex digits`: the tape header's spare bytes of a file.
        for line in seq.lines().filter(|l| l.starts_with("#spare\t")) {
            let mut columns = line.trim_end_matches('\r').split('\t').skip(1);
            if let (Some(name), Some(hex)) = (columns.next(), columns.next())
                && hex.len() == 8
                && let Some(entry) = files.iter_mut().find(|e| e.disc == name)
            {
                for (i, byte) in entry.spare.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0);
                }
            }
        }
        // `#block<TAB>DISCNAME<TAB>10 hex digits`: the tape header's block number (2 bytes),
        // length (2) and flags (1) of a file's last block.
        for line in seq.lines().filter(|l| l.starts_with("#block\t")) {
            let mut columns = line.trim_end_matches('\r').split('\t').skip(1);
            if let (Some(name), Some(hex)) = (columns.next(), columns.next())
                && hex.len() == 10
                && let Some(entry) = files.iter_mut().find(|e| e.disc == name)
            {
                for (i, byte) in entry.block.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0);
                }
            }
        }
        // `#padded<TAB>DISCNAME<TAB>hex`: a tape name with spaces at an end, as the tape
        // had it (the name column is trimmed).
        for line in seq.lines().filter(|l| l.starts_with("#padded\t")) {
            let mut columns = line.trim_end_matches('\r').split('\t').skip(1);
            if let (Some(name), Some(hex)) = (columns.next(), columns.next())
                && let Some(entry) = files.iter_mut().find(|e| e.disc == name)
            {
                entry.padded = Some(
                    (0..hex.len() / 2)
                        .filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok())
                        .map(|b| b as char)
                        .collect(),
                );
            }
        }
        TapeShim {
            files,
            cursor: None,
            vectors: None,
            rom_table: None,
            ext_vectors: None,
            plus1_state: None,
            plus1_swap: None,
            pending: None,
            irq: None,
            last_file: None,
            stall: None,
            hle: false,
        }
    }

    /// The text of a `SEQ` file for these (disc name, tape name, length) files.
    pub fn seq_text<'a>(files: impl IntoIterator<Item = (&'a str, &'a str, usize)>) -> String {
        files
            .into_iter()
            .map(|(disc, tape, len)| format!("{disc}\t{}\t{len}\n", render_tape_name(tape)))
            .collect()
    }

    /// As [`seq_text`](Self::seq_text), with a `#spare` line for each file whose tape header
    /// had spare bytes (`spares[i]` belongs to the i-th file).
    pub fn seq_text_with_spares<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str, usize)>,
        spares: &[[u8; 4]],
    ) -> String {
        Self::seq_text_with_headers(files, spares, &[])
    }

    /// As [`seq_text_with_spares`](Self::seq_text_with_spares), with a `#block` line for
    /// each file whose last tape block header is known (`blocks[i]` belongs to the i-th file).
    pub fn seq_text_with_headers<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str, usize)>,
        spares: &[[u8; 4]],
        blocks: &[[u8; 5]],
    ) -> String {
        let files: Vec<_> = files.into_iter().collect();
        let mut text = Self::seq_text(files.iter().copied());
        for (disc, tape, _) in &files {
            if tape.trim_matches(' ') != *tape && tape.chars().all(|c| (c as u32) < 256) {
                let hex: String = tape.chars().map(|c| format!("{:02X}", c as u32)).collect();
                text.push_str(&format!("#padded\t{disc}\t{hex}\n"));
            }
        }
        for ((disc, _, _), spare) in files.iter().zip(spares) {
            if *spare != [0; 4] {
                text.push_str(&format!(
                    "#spare\t{disc}\t{:02X}{:02X}{:02X}{:02X}\n",
                    spare[0], spare[1], spare[2], spare[3]
                ));
            }
        }
        for ((disc, _, _), b) in files.iter().zip(blocks) {
            if *b != [0; 5] {
                text.push_str(&format!(
                    "#block\t{disc}\t{:02X}{:02X}{:02X}{:02X}{:02X}\n",
                    b[0], b[1], b[2], b[3], b[4]
                ));
            }
        }
        text
    }

    /// The last tape block's number, length and flags of the file the last request was
    /// about, if known. The tape OS keeps them at `&3C6` to `&3CA` (call before
    /// [`take_file_len`](Self::take_file_len)).
    pub fn last_block(&self) -> Option<[u8; 5]> {
        let e = self.files.get(self.last_file?)?;
        (e.block != [0; 5]).then_some(e.block)
    }

    /// The spare header bytes of the file the last request was about, if it had any.
    /// (Call before [`take_file_len`](Self::take_file_len), which forgets the file.)
    pub fn last_spare(&self) -> Option<[u8; 4]> {
        let e = self.files.get(self.last_file?)?;
        (e.spare != [0; 4]).then_some(e.spare)
    }

    /// The tape name of the file the last request was about. The tape OS keeps the name
    /// of the file it last read at `&3B2` (padding included), and a program may use it.
    pub fn last_tape_name(&self) -> Option<&str> {
        let e = self.files.get(self.last_file?)?;
        Some(e.padded.as_deref().unwrap_or(&e.tape))
    }

    /// The load and execution addresses (low 16 bits) of the file the last request was
    /// about, as the tape OS keeps them in its header buffer, if the shim knows them.
    pub fn last_addresses(&self) -> Option<(u32, u32)> {
        let e = self.files.get(self.last_file?)?;
        (!e.data.is_empty()).then_some((
            (e.load_high as u32) << 16 | e.load as u32,
            (e.exec_high as u32) << 16 | e.exec as u32,
        ))
    }

    /// Give the shim the top 16 bits of each file's load and execution addresses, from
    /// `read` (by disc name). A disc keeps 18 bits; both top bits set mean `&FFFF`.
    pub fn attach_high(&mut self, read: impl Fn(&str) -> Option<(u32, u32)>) {
        let high = |a: u32| if (a >> 16) & 3 == 3 { 0xFFFF } else { 0 };
        for e in &mut self.files {
            if let Some((load, exec)) = read(&e.disc) {
                (e.load_high, e.exec_high) = (high(load), high(exec));
            }
        }
    }

    /// Give the shim each file's contents, load address and execution address, from
    /// `read` (by disc name).
    pub fn attach_data(&mut self, read: impl Fn(&str) -> Option<(Vec<u8>, u16, u16)>) {
        for e in &mut self.files {
            if let Some((data, load, exec)) = read(&e.disc) {
                (e.data, e.load, e.exec) = (data, load, exec);
            }
        }
    }

    /// Split `NAME rest` into the name and the rest. A quoted name ends at its closing
    /// quote, even with no space after it (`"NAME"1200`, `""0C00`): a loader may
    /// write the address straight after the name.
    fn split_name(text: &str) -> (&str, &str) {
        let text = text.trim_start();
        if let Some(quoted) = text.strip_prefix('"') {
            return match quoted.find('"') {
                Some(end) => (&quoted[..end], quoted[end + 1..].trim_start()),
                None => (quoted, ""),
            };
        }
        match text.split_once(' ') {
            Some((name, rest)) => (name, rest.trim_start()),
            None => (text, ""),
        }
    }

    /// Split a `*LOAD NAME ADDR`, `*RUN NAME` or `*/NAME` into the verb, the name and
    /// the address if there is one.
    fn load_or_run(command: &str) -> Option<(&'static str, String, Option<u16>)> {
        let text = command.trim_start_matches(['*', ' ']);
        if let Some(rest) = text.strip_prefix('/') {
            let (name, _) = Self::split_name(rest);
            return Some(("RUN", name.to_string(), None));
        }
        let letters = text.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        let (word, after) = text.split_at(letters);
        let upper = word.to_ascii_uppercase();
        let dotted = after.starts_with('.');
        let abbreviates = |full: &str| !upper.is_empty() && full.starts_with(&upper) && dotted;
        let verb = if upper == "LOAD" || abbreviates("LOAD") {
            "LOAD"
        } else if upper == "RUN" || abbreviates("RUN") {
            "RUN"
        } else {
            return None;
        };
        let (name, rest) = Self::split_name(after.trim_start_matches('.'));
        if name.is_empty() && rest.is_empty() && !after.contains('"') {
            return None;
        }
        let addr = rest
            .split_whitespace()
            .next()
            .and_then(|a| u16::from_str_radix(a.trim_start_matches(['&', '$']), 16).ok());
        Some((verb, name.to_string(), addr))
    }

    /// A `*LOAD NAME ADDR` that loads into the stack page or zero page (below
    /// `&200`): the disc filing system's own stack lives there, so the load would
    /// overwrite its return addresses (a tape filing system in the OS ROM keeps its
    /// state elsewhere). The shim does such a load itself: the address and the
    /// bytes to put there. The caller then has the command do nothing. After one,
    /// the program has code in the stack page and the disc filing system cannot be
    /// trusted with the stack any more, so the shim does the loads that follow too
    /// ([`hle_command`](Self::hle_command)).
    pub fn low_load(&mut self, command: &str) -> Option<(u16, Vec<u8>)> {
        let (verb, name, addr) = Self::load_or_run(command)?;
        let addr = addr.filter(|&a| verb == "LOAD" && a < 0x200)?;
        let i = self.find(&name)?;
        let entry = self.files.get(i).filter(|e| !e.data.is_empty())?;
        self.cursor = Some(i);
        self.last_file = Some(i);
        self.hle = true;
        Some((addr, entry.data.clone()))
    }

    /// When the shim is doing the loads (see [`low_load`](Self::low_load)): a
    /// `*LOAD`, `*RUN` or `*/` of a file it has, as the bytes, where they go, and for
    /// a run, where to go on.
    pub fn hle_command(&mut self, command: &str) -> Option<(u16, Vec<u8>, Option<u16>)> {
        if !self.hle {
            return None;
        }
        let (verb, name, addr) = Self::load_or_run(command)?;
        let i = self.find(&name)?;
        let entry = self.files.get(i).filter(|e| !e.data.is_empty())?;
        self.cursor = Some(i);
        self.last_file = Some(i);
        let (to, run) = match verb {
            "LOAD" => (addr.unwrap_or(entry.load), None),
            _ => (entry.load, Some(entry.exec)),
        };
        Some((to, entry.data.clone(), run))
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The position in the file list (for tests and diagnostics).
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    fn find(&self, requested: &str) -> Option<usize> {
        // A tape only goes forward: look after the file last read first (so a
        // second request for the same name gets the next file of that name, as on
        // a tape with several files called JUG), then, as if rewound, from the
        // start up to and including the last one read.
        let after = self.cursor.map_or(0, |c| c + 1);
        (after..self.files.len()).chain(0..after).find(|&i| {
            self.files[i].tape.eq_ignore_ascii_case(requested)
                || self.files[i].disc.eq_ignore_ascii_case(requested)
        })
    }

    /// The length of the file the last request was about, if it was about one
    /// (and forget it).
    pub fn take_file_len(&mut self) -> Option<usize> {
        self.last_file
            .take()
            .and_then(|i| self.files.get(i))
            .map(|e| e.len)
    }

    /// How long a tape would take to load a file of `len` bytes, in machine
    /// ticks (2 MHz): a leader of about five seconds, then 1200 baud, eleven bits a
    /// byte, with a 21-byte header on each 256-byte block.
    pub fn tape_ticks(len: usize) -> u64 {
        let bytes = len + 21 * len.div_ceil(256);
        ((5.0 + bytes as f64 * 11.0 / 1200.0) * 2_000_000.0) as u64
    }

    /// The disc name to use for a file the program asked for as `requested`, or
    /// `None` if it is to be left as it is. A blank name (or `""`) is the next
    /// file; a name on the tape is moved to its disc name; the position moves to
    /// the file named.
    pub fn file_name(&mut self, requested: &str) -> Option<String> {
        let requested = requested.trim().trim_matches('"');
        if let Some(done) = self.pending.take()
            && done.eq_ignore_ascii_case(requested)
        {
            return None;
        }
        if requested.is_empty() {
            let next = self.cursor.map_or(0, |c| c + 1);
            let entry = self.files.get(next)?;
            self.cursor = Some(next);
            self.last_file = Some(next);
            return Some(entry.disc.clone());
        }
        let i = self.find(requested)?;
        self.cursor = Some(i);
        self.last_file = Some(i);
        let disc = &self.files[i].disc;
        (!disc.eq_ignore_ascii_case(requested)).then(|| disc.clone())
    }

    /// The command to run instead of `command` (an `OSCLI` string), or `None` to
    /// leave it. Handles `*RUN`, `*LOAD`, `*/` (and their abbreviations) with a
    /// blank or tape name, and `*TAPE`.
    pub fn command(&mut self, command: &str) -> Option<String> {
        let text = command.trim_start_matches(['*', ' ']);
        let (verb, rest) = if let Some(rest) = text.strip_prefix('/') {
            ("RUN", rest)
        } else {
            let letters = text.chars().take_while(|c| c.is_ascii_alphabetic()).count();
            let (word, after) = text.split_at(letters);
            let upper = word.to_ascii_uppercase();
            if upper == "TAPE" && after.trim().is_empty() {
                return Some("DISC".to_string());
            }
            // `*OPT 0`, `2` and `3` are tape options (messages, error handling,
            // the gap between blocks); a disc filing system refuses them with
            // "Bad option", which a loader that set them for its tape would
            // trip over. They mean nothing on a disc: do nothing.
            if upper == "OPT" {
                let option: String = after
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                if matches!(option.as_str(), "0" | "2" | "3") {
                    return Some(String::new());
                }
                return None;
            }
            let abbreviates = |full: &str| !upper.is_empty() && full.starts_with(&upper);
            // `LO.NAME` or `LOAD NAME`: an abbreviation is ended by a dot.
            let dotted = after.starts_with('.');
            let rest = after.strip_prefix('.').unwrap_or(after);
            let verb = if abbreviates("RUN") && (dotted || upper == "RUN") {
                "RUN"
            } else if abbreviates("LOAD") && (dotted || upper == "LOAD") {
                "LOAD"
            } else {
                return None;
            };
            (verb, rest)
        };
        let (name, tail) = Self::split_name(rest);
        let tail = tail.trim();
        self.pending = None;
        self.last_file = None;
        let new = self.file_name(name);
        if self.last_file.is_some() {
            // The filing system will ask for this file itself in a moment.
            let asked = name.trim().trim_matches('"');
            self.pending = Some(new.clone().unwrap_or_else(|| asked.to_string()));
        }
        let new = new?;
        Some(if tail.is_empty() {
            format!("{verb} {new}")
        } else {
            format!("{verb} {new} {tail}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shim() -> TapeShim {
        TapeShim::parse(&TapeShim::seq_text([
            ("LOADER", "LOADER", 100),
            ("PART2", "\r", 20000),
            ("SCREEN", "SCREEN", 8448),
            ("GALA2IN", "Gala2Intro", 10),
            ("GAME", "GAME", 10),
        ]))
    }

    #[test]
    fn a_seq_file_gives_the_files_in_order_with_their_tape_names_spelled_out() {
        assert_eq!(render_tape_name("\r"), "|M");
        assert_eq!(render_tape_name(" A\u{3}B "), "A|CB");
        let s = shim();
        assert_eq!(s.len(), 5);
        assert!(TapeShim::parse("").is_empty());
        assert!(TapeShim::parse("no tab here").is_empty());
        assert_eq!(
            TapeShim::seq_text([("PART2", "\r", 500)]),
            "PART2\t|M\t500\n",
            "a CR is |M"
        );
    }

    #[test]
    fn a_tape_takes_time_and_the_shim_knows_how_long_for_the_file_asked_for() {
        let mut s = shim();
        assert_eq!(s.take_file_len(), None, "nothing asked for yet");
        s.file_name("PART2");
        assert_eq!(s.take_file_len(), Some(20000));
        assert_eq!(s.take_file_len(), None, "taken once");
        s.file_name("");
        assert_eq!(s.take_file_len(), Some(8448), "the next file, by no name");
        // 20000 bytes: 5 s of leader, 79 blocks of 21 more bytes, 11 bits at 1200 baud.
        let seconds = TapeShim::tape_ticks(20000) as f64 / 2e6;
        assert!(
            (seconds - 5.0 - (20000 + 79 * 21) as f64 * 11.0 / 1200.0).abs() < 0.01,
            "{seconds}"
        );
        assert!(
            TapeShim::tape_ticks(0) >= 10_000_000,
            "even an empty file has its leader"
        );
    }

    #[test]
    fn a_blank_name_is_the_next_file_after_the_last_one_read() {
        let mut s = shim();
        assert_eq!(s.file_name("LOADER"), None, "the first file, by its name");
        assert_eq!(s.cursor(), Some(0));
        assert_eq!(s.file_name(""), Some("PART2".into()));
        assert_eq!(
            s.file_name("\"\""),
            Some("SCREEN".into()),
            "quotes mean blank too"
        );
        assert_eq!(s.cursor(), Some(2));
        // A named read moves the position, as a tape's would.
        assert_eq!(s.file_name("GAME"), None);
        assert_eq!(s.cursor(), Some(4));
        assert_eq!(s.file_name(""), None, "nothing after the last file");
    }

    #[test]
    fn a_name_found_twice_gives_the_next_file_of_that_name() {
        let mut s =
            TapeShim::parse("PEEKO\tPEEKO\nPEEKO1\tpeeko\nJUG\tJUG\nJUG1\tJUG\nJUG2\tJUG\n");
        assert_eq!(s.file_name("PEEKO"), None, "the first, by name");
        assert_eq!(
            s.file_name("Peeko"),
            Some("PEEKO1".into()),
            "the next one of that name, not the same one again"
        );
        assert_eq!(s.file_name("JUG"), None);
        assert_eq!(s.file_name("JUG"), Some("JUG1".into()));
        assert_eq!(s.file_name("JUG"), Some("JUG2".into()));
        assert_eq!(s.file_name("JUG"), None, "rewound to the first");
        assert_eq!(s.cursor(), Some(2));
    }

    #[test]
    fn the_last_block_header_and_the_high_address_bytes_are_given_back() {
        let text = TapeShim::seq_text_with_headers(
            [("CODE", "CODE", 100)],
            &[],
            &[[0x03, 0x00, 0x40, 0x00, 0x81]],
        );
        assert!(text.contains("#block\tCODE\t0300400081\n"));
        let mut s = TapeShim::parse(&text);
        s.attach_data(|_| Some((vec![1], 0x3000, 0x3000)));
        s.attach_high(|_| Some((0x3F000 | 0x3000, 0x3F000 | 0x3000)));
        s.file_name("CODE");
        assert_eq!(s.last_block(), Some([0x03, 0x00, 0x40, 0x00, 0x81]));
        assert_eq!(s.last_addresses(), Some((0xFFFF_3000, 0xFFFF_3000)));
        s.attach_high(|_| Some((0x3000, 0x3000)));
        assert_eq!(
            s.last_addresses(),
            Some((0x3000, 0x3000)),
            "no top bits: &0000"
        );
    }

    #[test]
    fn a_tape_name_becomes_its_disc_name() {
        let mut s = shim();
        assert_eq!(s.file_name("Gala2Intro"), Some("GALA2IN".into()));
        assert_eq!(
            s.file_name("gala2intro"),
            Some("GALA2IN".into()),
            "case does not matter"
        );
        assert_eq!(s.cursor(), Some(3));
        assert_eq!(
            s.file_name("UNKNOWN"),
            None,
            "other names are left to the disc"
        );
        assert_eq!(s.cursor(), Some(3), "and do not move the position");
        assert_eq!(
            s.file_name("|M"),
            Some("PART2".into()),
            "a CR-named file as a command spells it"
        );
    }

    #[test]
    fn spare_header_bytes_travel_in_the_seq_file_and_are_given_back_for_the_last_file() {
        let text = TapeShim::seq_text_with_spares(
            [("LOADER", "LOADER", 5), ("GAME", "GAME", 9)],
            &[[0; 4], *b"Dyna"],
        );
        assert!(text.contains("#spare\tGAME\t44796E61\n") && !text.contains("#spare\tLOADER"));
        let mut s = TapeShim::parse(&text);
        assert_eq!(s.len(), 2, "the spare line is not a file");
        assert_eq!(s.last_spare(), None, "nothing asked for yet");
        s.file_name("LOADER");
        assert_eq!(s.last_spare(), None, "no spare bytes on the first");
        s.file_name("GAME");
        assert_eq!(s.last_spare(), Some(*b"Dyna"));
        assert!(s.take_file_len().is_some());
        assert_eq!(s.last_spare(), None, "forgotten with the file");
    }

    #[test]
    fn a_tape_name_keeps_the_spaces_it_ended_with_for_the_name_the_os_leaves_in_memory() {
        let text = TapeShim::seq_text_with_spares([("ASTRO", "ASTRO  ", 9), ("B", "B", 1)], &[]);
        assert!(
            text.contains(
                "#padded\tASTRO\t4153545220\n"
                    .replace("5220", "524F2020")
                    .as_str()
            )
        );
        assert!(!text.contains("#padded\tB"));
        let mut s = TapeShim::parse(&text);
        assert_eq!(s.last_tape_name(), None);
        s.file_name("ASTRO");
        assert_eq!(s.last_tape_name(), Some("ASTRO  "));
        s.file_name("B");
        assert_eq!(s.last_tape_name(), Some("B"));
    }

    #[test]
    fn a_quoted_name_needs_no_space_before_the_address() {
        let mut s = TapeShim::parse(&TapeShim::seq_text([
            ("ONE", "ONE", 1),
            ("FROOT2", "FROOT/2", 10),
            ("WAG2", "$WAG2", 10),
        ]));
        s.cursor = Some(0);
        assert_eq!(
            s.command("*L. \"\"0C00").as_deref(),
            Some("LOAD FROOT2 0C00")
        );
        assert_eq!(
            s.command("*LO.\"$WAG2\"1200").as_deref(),
            Some("LOAD WAG2 1200")
        );
        assert_eq!(s.command("*LOAD \"$WAG2\"").as_deref(), Some("LOAD WAG2"));
        assert_eq!(
            s.command("*RUN \"FROOT/2\" 1").as_deref(),
            Some("RUN FROOT2 1")
        );
        // A bare *LOAD with no name is not a load of a named file.
        assert!(TapeShim::load_or_run("*LOAD").is_none());
        assert_eq!(
            TapeShim::load_or_run("*LOAD \"UNCLOSED").unwrap().1,
            "UNCLOSED"
        );
    }

    #[test]
    fn commands_are_rewritten_by_verb() {
        let mut s = shim();
        s.file_name("LOADER");
        assert_eq!(s.command("*/"), Some("RUN PART2".into()));
        assert_eq!(
            s.command("*LOAD \"\" 3000"),
            Some("LOAD SCREEN 3000".into())
        );
        assert_eq!(s.command("*RUN Gala2Intro"), Some("RUN GALA2IN".into()));
        assert_eq!(
            s.command("*LO.Gala2Intro 5800"),
            Some("LOAD GALA2IN 5800".into())
        );
        assert_eq!(s.command("*R.GAME"), None, "already a disc name");
        assert_eq!(s.command("*/|M"), Some("RUN PART2".into()));
        assert_eq!(s.command("*tape"), Some("DISC".into()));
        for left_alone in [
            "*FX200,2", "*OPT1,0", "*LIB X", "*LIST", "*CAT", "*TAPE3", "*LOADER",
        ] {
            assert_eq!(s.command(left_alone), None, "{left_alone}");
        }
    }

    #[test]
    fn a_load_into_the_stack_page_is_done_by_the_shim() {
        let mut s = TapeShim::parse("QUEST21\tQUEST21\t4\nOTHER\tOTHER\t4\n");
        s.attach_data(|name| (name == "QUEST21").then(|| (vec![1, 2, 3, 4], 0x100, 0x100)));
        assert_eq!(
            s.low_load("*LOAD QUEST21 100"),
            Some((0x100, vec![1, 2, 3, 4]))
        );
        assert_eq!(s.cursor(), Some(0));
        assert_eq!(
            s.low_load("*L.QUEST21 &1F0"),
            Some((0x1F0, vec![1, 2, 3, 4]))
        );
        assert_eq!(
            s.low_load("*LOAD QUEST21 200"),
            None,
            "ordinary memory is the filing system's job"
        );
        assert_eq!(s.low_load("*LOAD QUEST21"), None, "no address given");
        assert_eq!(s.low_load("*RUN QUEST21 100"), None, "only loads");
        assert_eq!(s.low_load("*LOAD OTHER 100"), None, "a file with no data");
        assert_eq!(s.low_load("*LOAD NOSUCH 100"), None);
    }

    #[test]
    fn once_the_stack_page_is_loaded_the_shim_does_every_load_and_run() {
        let mut s = TapeShim::parse("QUEST21\tQUEST21\t4\nQUEST22\tQUEST22\t2\nGAME\tGAME\t3\n");
        s.attach_data(|name| match name {
            "QUEST21" => Some((vec![1, 2, 3, 4], 0x100, 0x100)),
            "QUEST22" => Some((vec![5, 6], 0xB60, 0xB60)),
            "GAME" => Some((vec![7, 8, 9], 0x1200, 0x2A43)),
            _ => None,
        });
        assert_eq!(
            s.hle_command("*LOAD QUEST22 B60"),
            None,
            "not before a load into the stack page"
        );
        assert!(s.low_load("*LOAD QUEST21 100").is_some());
        assert_eq!(
            s.hle_command("*LOAD QUEST22 B60"),
            Some((0xB60, vec![5, 6], None))
        );
        assert_eq!(
            s.hle_command("*LOAD QUEST22"),
            Some((0xB60, vec![5, 6], None)),
            "its own address"
        );
        assert_eq!(
            s.hle_command("*RUN GAME"),
            Some((0x1200, vec![7, 8, 9], Some(0x2A43)))
        );
        assert_eq!(
            s.hle_command("*/GAME"),
            Some((0x1200, vec![7, 8, 9], Some(0x2A43)))
        );
        assert_eq!(s.hle_command("*FX200,2"), None);
        assert_eq!(s.hle_command("*LOAD NOSUCH 100"), None);
    }

    #[test]
    fn tape_options_do_nothing_on_a_disc() {
        let mut s = shim();
        for tape_only in ["*OPT2,1", "*OPT 2,1", "*opt3,5", "*OPT0,1"] {
            assert_eq!(s.command(tape_only), Some(String::new()), "{tape_only}");
        }
        assert_eq!(
            s.command("*OPT1,0"),
            None,
            "the disc's own options are left"
        );
    }

    #[test]
    fn a_bare_run_or_load_takes_the_next_file() {
        let mut s = shim();
        s.file_name("LOADER");
        assert_eq!(s.command("*RUN"), Some("RUN PART2".into()));
        assert_eq!(s.command("*LOAD"), Some("LOAD SCREEN".into()));
        assert_eq!(s.command("*/"), Some("RUN GALA2IN".into()));
    }
}
