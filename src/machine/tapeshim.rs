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
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
        let files = seq
            .lines()
            .filter_map(|line| {
                let (disc, tape) = line.trim_end_matches('\r').split_once('\t')?;
                Some(Entry {
                    disc: disc.to_string(),
                    tape: tape.to_string(),
                })
            })
            .collect();
        TapeShim {
            files,
            cursor: None,
            vectors: None,
        }
    }

    /// The text of a `SEQ` file for these (disc name, tape name) pairs.
    pub fn seq_text<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
        files
            .into_iter()
            .map(|(disc, tape)| format!("{disc}\t{}\n", render_tape_name(tape)))
            .collect()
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
        let from = self.cursor.unwrap_or(0);
        // The next one of that name, looking forward first as a tape does.
        (from..self.files.len()).chain(0..from).find(|&i| {
            self.files[i].tape.eq_ignore_ascii_case(requested)
                || self.files[i].disc.eq_ignore_ascii_case(requested)
        })
    }

    /// The disc name to use for a file the program asked for as `requested`, or
    /// `None` if it is to be left as it is. A blank name (or `""`) is the next
    /// file; a name on the tape is moved to its disc name; the position moves to
    /// the file named.
    pub fn file_name(&mut self, requested: &str) -> Option<String> {
        let requested = requested.trim().trim_matches('"');
        if requested.is_empty() {
            let next = self.cursor.map_or(0, |c| c + 1);
            let entry = self.files.get(next)?;
            self.cursor = Some(next);
            return Some(entry.disc.clone());
        }
        let i = self.find(requested)?;
        self.cursor = Some(i);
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
        let rest = rest.trim_start();
        let (name, tail) = match rest.split_once(' ') {
            Some((name, tail)) => (name, tail.trim()),
            None => (rest, ""),
        };
        let new = self.file_name(name)?;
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
            ("LOADER", "LOADER"),
            ("PART2", "\r"),
            ("SCREEN", "SCREEN"),
            ("GALA2IN", "Gala2Intro"),
            ("GAME", "GAME"),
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
            TapeShim::seq_text([("PART2", "\r")]),
            "PART2\t|M\n",
            "a CR is |M"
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
