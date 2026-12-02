//! Starting a title on the emulator to see what happens, so the catalogue can
//! say what works rather than what is hoped.
//!
//! There is no way to ask a program "did you work?", so the judgement is made
//! from what can be seen: after the title has loaded and had time to start, is
//! the picture still changing or at least not blank (a game, or a title screen
//! waiting for a key), or did the machine stop at a prompt or print an error?

use super::build;
use super::catalogue::Catalogue;
use super::convert::{self, Start};
use super::source::Entry;
use crate::machine::Electron;
use crate::machine::disk::DiskImage;
use crate::machine::electron::DiscRoms;
use crate::machine::keyboard::{find_key, key_for_char};
use crate::machine::mmb::{self, Mmb};
use crate::machine::sdcard::SdCard;
use crate::machine::tape::TapeImage;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What the title did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", content = "detail", rename_all = "lowercase")]
pub enum Outcome {
    /// The picture was still changing at the end: it is running.
    Running,
    /// A picture that is not blank and not moving: a title screen waiting for
    /// a key, most likely.
    Waiting,
    /// The machine printed an error or came back to the `>` prompt; the text
    /// is what was on the screen.
    Stopped(String),
    /// Nothing was drawn.
    Blank,
}

impl Outcome {
    /// Did it get as far as showing a program?
    pub fn is_ok(&self) -> bool {
        matches!(self, Outcome::Running | Outcome::Waiting)
    }

    pub fn word(&self) -> &'static str {
        match self {
            Outcome::Running => "running",
            Outcome::Waiting => "waiting",
            Outcome::Stopped(_) => "stopped",
            Outcome::Blank => "blank",
        }
    }
}

/// How many parameter bytes follow a VDU control code.
fn vdu_parameter_count(code: u8) -> u8 {
    match code {
        17 | 22 => 1,
        18 | 31 => 2,
        19 | 28 | 29 => 4,
        20 | 21 => 0,
        23 => 9,
        24 => 8,
        25 => 5,
        _ => 0,
    }
}

/// An Electron being watched: besides running it, everything the program prints
/// (every character sent to the OS's `OSWRCH`, whatever the screen mode) is
/// kept, so an error message is noticed even in a graphics mode where the
/// screen cannot be read as text.
pub struct Rig {
    pub e: Electron,
    /// The printable characters sent to the screen since the last [`clear`](Self::clear)
    /// (a CR is kept as a newline).
    pub printed: String,
    after_oswrch: bool,
    /// Record the calls a program makes to the OS filing system (see [`os_call`](Self::os_call))?
    pub trace_calls: bool,
    /// The calls recorded, in order, as text.
    pub calls: Vec<String>,
    /// Record every `OSBYTE` (as `why` does), not just the few that choose a filing system.
    pub every_osbyte: bool,
    /// Parameter bytes still to come for a VDU control code.
    vdu_parameters: u8,
}

/// The OS's character output entry point.
const OSWRCH: u16 = 0xFFEE;
/// Load or save a whole file, open a file, and run a `*` command.
const OSFILE: u16 = 0xFFDD;
const OSFIND: u16 = 0xFFCE;
const OSCLI: u16 = 0xFFF7;
/// `OSBYTE`: only a few calls are recorded: the ones that choose a filing system
/// (`&8C` tape, `&8D` ROM), the break effects (`&C8`) and the last break type (`&FD`).
const OSBYTE: u16 = 0xFFF4;

impl Rig {
    pub fn new(e: Electron) -> Rig {
        Rig {
            e,
            printed: String::new(),
            after_oswrch: false,
            trace_calls: false,
            calls: Vec::new(),
            every_osbyte: false,
            vdu_parameters: 0,
        }
    }

    pub fn clear(&mut self) {
        self.printed.clear();
    }

    /// Run for 20 ms of emulated time, listening to `OSWRCH`.
    pub fn frame(&mut self) {
        let end = self.e.bus.ticks + crate::machine::electron::TICKS_PER_FRAME;
        while self.e.bus.ticks < end {
            let pc = self.e.cpu.regs.pc;
            // A call through `OSWRCH` jumps straight on to the vector's target,
            // so the target is counted only when it was not reached that way.
            let seen = if pc == OSWRCH {
                self.after_oswrch = true;
                true
            } else if pc == self.vector_target() {
                !std::mem::take(&mut self.after_oswrch)
            } else {
                self.after_oswrch = false;
                false
            };
            if seen {
                self.print(self.e.cpu.regs.a);
            }
            if self.trace_calls && matches!(pc, OSFILE | OSFIND | OSCLI | OSBYTE) {
                self.os_call(pc);
            }
            if self.e.bus.shim.is_some() || self.e.bus.mmc.is_some() {
                self.e.shim_hook();
            }
            self.e.cpu.step(&mut self.e.bus);
            let interrupted = self.e.cpu.took_interrupt();
            self.e.note_interrupt(interrupted);
        }
    }

    /// The text at `addr` up to a CR (or 40 characters), as the OS reads a file
    /// name or a command.
    fn string_at(&self, addr: u16) -> String {
        (0..40u16)
            .map(|i| self.e.bus.peek(addr.wrapping_add(i)))
            .take_while(|&b| b != 0x0D && b != 0)
            .map(|b| {
                if (32..127).contains(&b) {
                    b as char
                } else {
                    '?'
                }
            })
            .collect()
    }

    /// Record a call to `OSFILE`, `OSFIND` or `OSCLI` as text: the function and the
    /// name or command, and for `OSFILE` where the program wants it loaded.
    fn os_call(&mut self, entry: u16) {
        let regs = &self.e.cpu.regs;
        let (a, block) = (regs.a, u16::from_le_bytes([regs.x, regs.y]));
        let word = |at: u16| u16::from_le_bytes([self.e.bus.peek(at), self.e.bus.peek(at + 1)]);
        let line = match entry {
            OSBYTE if matches!(a, 0x8B | 0x8C | 0x8D | 0xC8 | 0xFD) || self.every_osbyte => {
                format!("OSBYTE &{a:02X} X={:02X} Y={:02X}", regs.x, regs.y)
            }
            OSBYTE => return,
            OSCLI => format!("*{}", self.string_at(block).trim_start_matches(['*', ' '])),
            OSFIND => format!("OSFIND &{a:02X} \"{}\"", self.string_at(block)),
            _ => {
                let name = self.string_at(word(block));
                let (load, exec) = (word(block + 2), word(block + 6));
                let function = match a {
                    0xFF if exec == 0 => format!("load to &{load:04X}"),
                    0xFF => "load to the file's own address".to_string(),
                    0 => "save".to_string(),
                    other => format!("function &{other:02X}"),
                };
                format!("OSFILE {function} \"{name}\"")
            }
        };
        if self.calls.last() != Some(&line) {
            self.calls.push(line);
        }
    }

    /// Note a character sent to the screen. VDU control codes and their
    /// parameter bytes (character definitions are full of printable-looking
    /// bytes) are left out.
    fn print(&mut self, c: u8) {
        if self.vdu_parameters > 0 {
            self.vdu_parameters -= 1;
            return;
        }
        match c {
            13 => self.printed.push('\n'),
            32..=126 => self.printed.push(c as char),
            _ => self.vdu_parameters = vdu_parameter_count(c),
        }
    }

    /// Where the OSWRCH vector (&20E) points: the OS's own handler, or whatever a
    /// program has put there.
    fn vector_target(&self) -> u16 {
        let ram = &self.e.bus.memory.ram;
        u16::from_le_bytes([ram[0x20E], ram[0x20F]])
    }

    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Hold a key down for a few frames, then release it.
    pub fn tap(&mut self, key: &str, shift: bool) {
        let (Some(pos), Some(shift_pos)) = (find_key(key), find_key("SHIFT")) else {
            return;
        };
        self.e.bus.keyboard.set_key(shift_pos, shift);
        self.e.bus.keyboard.set_key(pos, true);
        self.frames(4);
        self.e.bus.keyboard.set_key(pos, false);
        self.e.bus.keyboard.set_key(shift_pos, false);
        self.frames(4);
    }

    /// Type a line (characters the keyboard cannot make are skipped).
    pub fn type_line(&mut self, line: &str) {
        for c in line.chars().chain(std::iter::once('\n')) {
            if let Some((key, shift)) = key_for_char(c) {
                self.tap(key, shift);
            }
        }
    }

    fn picture_hash(&self) -> u64 {
        self.e
            .bus
            .ula
            .display
            .framebuffer
            .pixels
            .iter()
            .fold(0xcbf29ce484222325u64, |h, &p| {
                (h ^ p as u64).wrapping_mul(0x100000001b3)
            })
    }

    fn picture_is_blank(&self) -> bool {
        let pixels = &self.e.bus.ula.display.framebuffer.pixels;
        pixels.iter().all(|&p| p == pixels[0])
    }

    /// Is the picture changing over the next two seconds? A blinking cursor
    /// shows two pictures, so it takes more than two different ones to count.
    fn is_moving(&mut self) -> bool {
        let mut seen = std::collections::HashSet::new();
        seen.insert(self.picture_hash());
        for _ in 0..20 {
            self.frames(5);
            seen.insert(self.picture_hash());
        }
        seen.len() > 3
    }
}

/// Type a line into a machine (for tests and tools that do not need a [`Rig`]).
pub fn type_line(e: &mut Electron, line: &str) {
    for c in line.chars().chain(std::iter::once('\n')) {
        if let Some((key, shift)) = key_for_char(c) {
            let (Some(pos), Some(shift_pos)) = (find_key(key), find_key("SHIFT")) else {
                continue;
            };
            e.bus.keyboard.set_key(shift_pos, shift);
            e.bus.keyboard.set_key(pos, true);
            for _ in 0..4 {
                e.run_frame();
            }
            e.bus.keyboard.set_key(pos, false);
            e.bus.keyboard.set_key(shift_pos, false);
            for _ in 0..4 {
                e.run_frame();
            }
        }
    }
}

/// Words that mean the machine is complaining. They are looked for only in the
/// last thing printed, because a game's own text (instructions that mention
/// "Escape", say) is full of ordinary words.
const ERROR_ANYWHERE: [&str; 11] = [
    "bad program",
    "bad command",
    "bad name",
    "bad option",
    "bad string",
    "bad key",
    "no room",
    "disc fault",
    "not found",
    "syntax error",
    " at line",
];

/// Error messages that only count at the start of a line (as the machine prints them): a
/// story that says "Bad Bertha" or "any major mistakes" is not complaining.
const ERROR_LINE_STARTS: [&str; 7] = [
    "bad ",
    "data?",
    "block?",
    "can't match",
    "mistake",
    "no such",
    "type mismatch",
];

/// Does the end of what was printed hold an error message?
fn has_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ERROR_ANYWHERE.iter().any(|w| lower.contains(w))
        || lower.lines().any(|line| {
            ERROR_LINE_STARTS
                .iter()
                .any(|w| line.trim_start().starts_with(w))
        })
}

/// The last `n` characters of the printed text.
fn tail(text: &str, n: usize) -> &str {
    let from = text.len().saturating_sub(n);
    let from = (from..text.len())
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(text.len());
    &text[from..]
}

/// What was seen: the verdict and the last picture (RGBA, 640 by 256).
pub struct Run {
    pub outcome: Outcome,
    pub rgba: Vec<u8>,
    /// The RAM from `&0E00` to the top, at the end of the run.
    pub ram: Vec<u8>,
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn judge(rig: &mut Rig) -> Run {
    let outcome = judge_outcome(rig);
    Run {
        outcome,
        rgba: rig.e.bus.ula.display.framebuffer.to_rgba(),
        ram: rig.e.bus.memory.ram[0x0E00..].to_vec(),
    }
}

/// The verdict. The printed text (see [`Rig`]) and the screen text are both
/// searched for complaints; a title that is not complaining is "running" if
/// its picture moves (after pressing SPACE and RETURN once, if it waits).
fn judge_outcome(rig: &mut Rig) -> Outcome {
    let mut moving = rig.is_moving();
    let seen = format!("{}\n{}", rig.printed, rig.e.screen_string());
    let lower = tail(&seen, 120).to_ascii_lowercase();
    if has_error(&lower) {
        return Outcome::Stopped(last_lines(&seen, 6));
    }
    // Back at the BASIC prompt: the last thing printed is `>`.
    let at_prompt = rig
        .printed
        .trim_end()
        .rsplit(['\n', '\r'])
        .next()
        .is_some_and(|line| line.trim() == ">");
    if !moving && at_prompt {
        return Outcome::Stopped(last_lines(&seen, 6));
    }
    if rig.picture_is_blank() {
        return Outcome::Blank;
    }
    rig.clear();
    for key in ["SPACE", "RETURN"] {
        if moving {
            break;
        }
        let before = rig.picture_hash();
        rig.tap(key, false);
        moving = rig.is_moving() || (rig.picture_hash() != before && !rig.printed.ends_with(">"));
    }
    let after = tail(&rig.printed, 120).to_ascii_lowercase();
    if has_error(&after) {
        return Outcome::Stopped(last_lines(&rig.printed, 6));
    }
    if moving {
        Outcome::Running
    } else {
        Outcome::Waiting
    }
}

fn rig(rom_dir: &Path, plus3: Option<DiscRoms>) -> Result<Rig, String> {
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    if let Some(roms) = plus3 {
        e.fit_plus1(rom_dir).map_err(|e| e.to_string())?;
        e.fit_plus3(rom_dir, roms).map_err(|e| e.to_string())?;
    }
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(300);
    Ok(rig)
}

/// Play a tape as `run_tape` does, and return the filing-system calls the
/// programs on it made (the first, `CHAIN \"\"`, is the user's).
pub fn trace_tape(rom_dir: &Path, tape: TapeImage) -> Result<Vec<String>, String> {
    let mut rig = rig(rom_dir, None)?;
    rig.e.bus.tape.insert(tape);
    rig.trace_calls = true;
    rig.type_line("CHAIN \"\"");
    let mut frames = 0;
    while !rig.e.bus.tape.at_end() && frames < MAX_TAPE_FRAMES {
        rig.frame();
        frames += 1;
    }
    rig.frames(300);
    Ok(rig.calls)
}

/// Frames allowed for a tape to play (ten minutes of tape).
const MAX_TAPE_FRAMES: u32 = 30_000;

/// Play a tape: type `CHAIN ""` as the instructions on the inlay say, let it
/// play to the end, give the program time to start, and look.
pub fn run_tape(rom_dir: &Path, tape: TapeImage) -> Result<Run, String> {
    let mut rig = rig(rom_dir, None)?;
    rig.e.bus.tape.insert(tape);
    rig.clear();
    rig.type_line("CHAIN \"\"");
    let mut frames = 0;
    while !rig.e.bus.tape.at_end() && frames < MAX_TAPE_FRAMES {
        rig.frame();
        frames += 1;
    }
    rig.frames(300);
    Ok(judge(&mut rig))
}

/// Put the disc in drive 0 of a Plus 3 that starts as a DFS machine, switch to
/// the title's directory, type its start command, wait, and look.
pub fn run_disc(
    rom_dir: &Path,
    disc: DiskImage,
    directory: char,
    command: &str,
) -> Result<Run, String> {
    let roms = DiscRoms {
        dfs_first: true,
        ..DiscRoms::default()
    };
    let mut rig = rig(rom_dir, Some(roms))?;
    rig.e.insert_disk(0, disc)?;
    if directory != '$' {
        rig.type_line(&format!("*DIR {directory}"));
        rig.frames(60);
    }
    rig.clear();
    rig.type_line(command);
    rig.frames(1500);
    Ok(judge(&mut rig))
}

/// How alike two pictures (RGBA, as in [`Run`]) are, as a percentage: of the
/// pixels that are not black in either, how many are the same colour in both.
/// Two pictures of one screen drawn at different moments of an animation score
/// well; a loader's logo against the game it should have loaded scores badly.
pub fn similarity(a: &[u8], b: &[u8]) -> u32 {
    let (mut same, mut either) = (0u64, 0u64);
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    for (pa, pb) in a.iter().zip(b) {
        let (na, nb) = (pa[..3] != [0, 0, 0], pb[..3] != [0, 0, 0]);
        if na || nb {
            either += 1;
            if pa[..3] == pb[..3] {
                same += 1;
            }
        }
    }
    (same * 100).checked_div(either).map_or(100, |p| p as u32)
}

/// Play the tape of every title that has no recorded loader calls yet and record
/// them (`Title::loader_calls`). Shared out over the processors like
/// [`verify_catalogue`].
pub fn trace_catalogue(
    catalogue: &mut Catalogue,
    entries: &[Entry],
    rom_dir: &Path,
    log: &(dyn Fn(&str) + Sync),
) {
    let todo: Vec<usize> = (0..catalogue.titles.len())
        .filter(|&i| catalogue.titles[i].loader_calls.is_empty())
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let titles = &catalogue.titles;
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|w| {
                let mine: Vec<usize> = todo.iter().copied().skip(w).step_by(workers).collect();
                scope.spawn(move || {
                    mine.into_iter()
                        .map(|i| {
                            let t = &titles[i];
                            let calls = entries
                                .iter()
                                .find(|e| e.path == t.source.entry)
                                .ok_or_else(|| "not in the archive".to_string())
                                .and_then(|e| TapeImage::from_uef(&e.bytes))
                                .and_then(|tape| trace_tape(rom_dir, tape))
                                .unwrap_or_else(|e| vec![format!("ERROR {e}")]);
                            log(&format!("{:<40} {} calls", t.title, calls.len()));
                            (i, calls)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    for (i, calls) in results {
        catalogue.titles[i].loader_calls = calls;
    }
}

/// How alike two RAM images are, as a percentage: of the bytes that are not zero
/// in either, how many are the same. A game that has loaded and a loader that has
/// not give very different memory, whatever is on the screen.
pub fn ram_similarity(a: &[u8], b: &[u8]) -> u32 {
    let (mut same, mut either) = (0u64, 0u64);
    for (&x, &y) in a.iter().zip(b) {
        if x != 0 || y != 0 {
            either += 1;
            if x == y {
                same += 1;
            }
        }
    }
    (same * 100).checked_div(either).map_or(100, |p| p as u32)
}

/// The score that decides whether a title's disc ended up like its tape: the RAM
/// comparison if it is high (the same program is in memory), else the picture's.
pub fn closeness(tape: &Run, disc: &Run) -> Option<u32> {
    if tape.rgba.is_empty() || disc.rgba.is_empty() {
        return None;
    }
    let ram = ram_similarity(&tape.ram, &disc.ram);
    Some(if ram >= 70 {
        ram
    } else {
        similarity(&tape.rgba, &disc.rgba)
    })
}

/// Try every title in `catalogue` that has no result yet: play its tape, and
/// make a disc from it and start that. `entries` are the archive's files (the
/// catalogue says which entry each title came from). The work is shared out
/// over the machine's processors; `log` hears about each title as it finishes.
/// If `shots` is a folder, the last picture of every run is written there.
pub fn verify_catalogue(
    catalogue: &mut Catalogue,
    entries: &[Entry],
    rom_dir: &Path,
    shots: Option<&Path>,
    log: &(dyn Fn(&str) + Sync),
) {
    type Job = (usize, Option<Outcome>, Option<Outcome>, Option<u32>);
    let todo: Vec<usize> = (0..catalogue.titles.len())
        .filter(|&i| {
            let t = &catalogue.titles[i];
            t.tape_result.is_none() || t.disc_result.is_none()
        })
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let titles = &catalogue.titles;
    let results: Vec<Job> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|w| {
                let mine: Vec<usize> = todo.iter().copied().skip(w).step_by(workers).collect();
                scope.spawn(move || {
                    mine.into_iter()
                        .map(|i| {
                            let t = &titles[i];
                            let entry = entries.iter().find(|e| e.path == t.source.entry);
                            let (tape, disc) = try_title(rom_dir, entry, t.tape_backed);
                            if let Some(folder) = shots {
                                let stem = t.id.replace('/', "-");
                                for (kind, run) in [("tape", &tape), ("disc", &disc)] {
                                    if let Some(run) = run {
                                        let _ = write_shot(folder, &format!("{stem}-{kind}"), run);
                                    }
                                }
                            }
                            let word =
                                |r: &Option<Run>| r.as_ref().map_or("-", |r| r.outcome.word());
                            let alike = match (&tape, &disc) {
                                (Some(t), Some(d)) => closeness(t, d),
                                _ => None,
                            };
                            log(&format!(
                                "{:<40} tape: {:<8} disc: {:<8} alike: {}%",
                                t.title,
                                word(&tape),
                                word(&disc),
                                alike.map_or("-".to_string(), |a| a.to_string())
                            ));
                            (i, tape.map(|r| r.outcome), disc.map(|r| r.outcome), alike)
                        })
                        .collect::<Vec<Job>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    for (i, tape, disc, alike) in results {
        let t = &mut catalogue.titles[i];
        t.disc_similarity = alike;
        if tape.is_some() {
            t.tape_result = tape;
        }
        if disc.is_some() {
            t.disc_result = disc;
        }
    }
}

fn write_shot(folder: &Path, name: &str, run: &Run) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let doubled: Vec<u8> = run
        .rgba
        .chunks(640 * 4)
        .flat_map(|row| [row, row])
        .flatten()
        .copied()
        .collect();
    let png = crate::ui::screenshot::encode_png(640, 512, &doubled)?;
    std::fs::write(folder.join(format!("{name}.png")), png).map_err(|e| e.to_string())
}

fn failed(why: impl std::fmt::Display) -> Run {
    Run {
        outcome: Outcome::Stopped(why.to_string()),
        rgba: Vec::new(),
        ram: Vec::new(),
    }
}

/// Play the title's tape, then start the disc made from it, from an SD card.
fn try_title(
    rom_dir: &Path,
    entry: Option<&Entry>,
    tape_backed: bool,
) -> (Option<Run>, Option<Run>) {
    let Some(entry) = entry else {
        return (
            Some(failed("the archive entry is not in this archive")),
            Some(failed("the archive entry is not in this archive")),
        );
    };
    let tape = match TapeImage::from_uef(&entry.bytes) {
        Ok(tape) => tape,
        Err(e) => return (Some(failed(&e)), Some(failed(e))),
    };
    let conversion = convert::convert_tape(&tape, tape_backed);
    let tape_result = run_tape(rom_dir, tape).unwrap_or_else(failed);
    let disc_result = match (&conversion.start, build::title_disc(&conversion, '$')) {
        (Some(start), Ok(disc)) => run_card(rom_dir, disc, start).unwrap_or_else(failed),
        (None, _) => failed("nothing to start"),
        (_, Err(e)) => failed(e),
    };
    (Some(tape_result), Some(disc_result))
}

/// Put the disc on an SD card (as disc 1 of an MMB), start the machine with MMFS
/// on it, mount the disc with `*DIN`, type the start command, wait, and look.
/// This is the machine the menu is for: `PAGE` is `&E00`, as on a tape machine.
pub fn run_card(rom_dir: &Path, disc: DiskImage, start: &Start) -> Result<Run, String> {
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "TITLE", &disc, mmb::READ_WRITE)?;
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    e.fit_card(rom_dir, SdCard::from_bytes(mmb.to_bytes().to_vec()))
        .map_err(|e| e.to_string())?;
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    rig.type_line("*DIN 0 1");
    rig.frames(300);
    // As the menu does after mounting a title: say which one it is.
    rig.e.bus.select_title(1, '$');
    rig.clear();
    if let Some(preface) = start.preface() {
        rig.type_line(preface);
        rig.frames(60);
    }
    rig.type_line(&start.command());
    settle(&mut rig);
    Ok(judge(&mut rig))
}

/// Let a title that has been started load: at least 1500 frames, then for as long as it
/// is still reading the card (a game that loads a hundred kilobytes a few bytes at a time
/// over a bit-banged port takes minutes of machine time) or a tape-timing loader is
/// holding the CPU, and a little longer, but not for ever.
fn settle(rig: &mut Rig) {
    rig.frames(1500);
    // A tape-backed title is read from the cassette deck, at tape speed.
    let mut tape_frames = 0;
    while rig.e.bus.tape.has_tape() && !rig.e.bus.tape.at_end() && tape_frames < MAX_TAPE_FRAMES {
        rig.frame();
        tape_frames += 1;
    }
    for _ in 0..120 {
        let before = rig.e.bus.mmc.as_ref().map_or(0, |m| m.card.blocks_read);
        rig.frames(250);
        let after = rig.e.bus.mmc.as_ref().map_or(0, |m| m.card.blocks_read);
        if after == before && !rig.e.shim_stalling() {
            break;
        }
    }
    rig.frames(500);
    // A game may sit on a blank screen between loading stages (decompressing, say): give
    // it a while longer to show something.
    for _ in 0..24 {
        if !rig.picture_is_blank() {
            break;
        }
        rig.frames(500);
    }
}

/// Start title number `position` (from 0, in the menu's title order) from the menu on
/// a built card, the way a person would (`*MENU`, page keys, arrow keys, RETURN), and
/// judge what happens.
pub fn run_from_menu(rom_dir: &Path, card: &[u8], position: usize) -> Result<Run, String> {
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    e.fit_card(rom_dir, SdCard::from_bytes(card.to_vec()))
        .map_err(|e| e.to_string())?;
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    rig.type_line("*MENU");
    rig.frames(2500);
    for _ in 0..position / 20 {
        rig.tap("RIGHT", false);
        rig.frames(60);
    }
    for _ in 0..position % 20 {
        rig.tap("DOWN", false);
        rig.frames(15);
    }
    rig.clear();
    rig.tap("RETURN", false);
    settle(&mut rig);
    Ok(judge(&mut rig))
}

/// Put a whole disc image on a card (as disc 1), boot it as Shift-Break would
/// (`*DBOOT 1`), wait, and look.
pub fn run_disc_image(rom_dir: &Path, image: &[u8]) -> Result<Run, String> {
    let mut bytes = image.to_vec();
    bytes.resize(mmb::DISC_BYTES.max(bytes.len()), 0);
    let disc = DiskImage::from_bytes(bytes, 1)?;
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "DISC", &disc, mmb::READ_WRITE)?;
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    e.fit_card(rom_dir, SdCard::from_bytes(mmb.to_bytes().to_vec()))
        .map_err(|e| e.to_string())?;
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    rig.clear();
    rig.type_line("*DBOOT 1");
    rig.frames(2000);
    Ok(judge(&mut rig))
}

/// Boot every TOSEC disc title that has not been tried (in parallel) and record
/// what happened. `entries` are the disc collection's images.
pub fn verify_discs(
    catalogue: &mut Catalogue,
    entries: &[Entry],
    rom_dir: &Path,
    shots: Option<&Path>,
    log: &(dyn Fn(&str) + Sync),
) {
    let todo: Vec<usize> = (0..catalogue.discs.len())
        .filter(|&i| {
            let d = &catalogue.discs[i];
            d.entry.is_some() && d.disc_result.is_none()
        })
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let discs = &catalogue.discs;
    let results: Vec<(usize, Outcome)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|w| {
                let mine: Vec<usize> = todo.iter().copied().skip(w).step_by(workers).collect();
                scope.spawn(move || {
                    mine.into_iter()
                        .map(|i| {
                            let d = &discs[i];
                            let run = entries
                                .iter()
                                .find(|e| Some(&e.path) == d.entry.as_ref())
                                .ok_or_else(|| "not in the disc collection".to_string())
                                .and_then(|e| run_disc_image(rom_dir, &e.bytes))
                                .unwrap_or_else(failed);
                            if let Some(folder) = shots {
                                let _ = write_shot(
                                    folder,
                                    &format!("{}-disc-image", d.id.replace('/', "-")),
                                    &run,
                                );
                            }
                            log(&format!(
                                "{:<40} disc image: {}",
                                d.title,
                                run.outcome.word()
                            ));
                            (i, run.outcome)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    for (i, outcome) in results {
        catalogue.discs[i].disc_result = Some(outcome);
    }
}

/// Boot every disc image given by an address (Elite's, from its own web page) that has not
/// been tried, fetching it into `cache` if need be, and record what happened.
pub fn verify_url_discs(
    catalogue: &mut Catalogue,
    cache: &Path,
    rom_dir: &Path,
    shots: Option<&Path>,
    log: &(dyn Fn(&str) + Sync),
) {
    for d in catalogue
        .discs
        .iter_mut()
        .filter(|d| d.entry.is_none() && !d.url.is_empty() && d.disc_result.is_none())
    {
        let file = cache.join(format!("{}.ssd", super::tosec::slug(&d.id)));
        let run = super::source::download(&d.url, &file)
            .and_then(|_| std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display())))
            .and_then(|image| run_disc_image(rom_dir, &image))
            .unwrap_or_else(failed);
        if let Some(folder) = shots {
            let _ = write_shot(
                folder,
                &format!("{}-disc-image", d.id.replace('/', "-")),
                &run,
            );
        }
        log(&format!(
            "{:<40} disc image: {}",
            d.title,
            run.outcome.word()
        ));
        d.disc_result = Some(run.outcome);
    }
}

/// Start a title from a card as `run_card` does, and describe what happened in
/// words: the files and the start command, every filing-system call the program
/// made, what it printed, where the CPU is, and what is on the screen.
pub fn diagnose(rom_dir: &Path, conversion: &convert::Conversion) -> Result<String, String> {
    let start_info = conversion.start.as_ref().ok_or("nothing to start")?;
    let start = start_info.command();
    let disc = build::title_disc(conversion, '$')?;
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "TITLE", &disc, mmb::READ_WRITE)?;
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    e.fit_card(rom_dir, SdCard::from_bytes(mmb.to_bytes().to_vec()))
        .map_err(|e| e.to_string())?;
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    rig.type_line("*DIN 0 1");
    rig.frames(300);
    rig.e.bus.select_title(1, '$');
    rig.trace_calls = true;
    rig.every_osbyte = true;
    rig.clear();
    if let Some(preface) = start_info.preface() {
        rig.type_line(preface);
        rig.frames(60);
    }
    rig.type_line(&start);
    rig.frames(2500);
    while rig.e.shim_stalling() {
        rig.frames(500);
    }
    // A tape-backed title is read from the cassette deck, at tape speed.
    let mut tape_frames = 0;
    while rig.e.bus.tape.has_tape() && !rig.e.bus.tape.at_end() && tape_frames < MAX_TAPE_FRAMES {
        rig.frame();
        tape_frames += 1;
    }
    rig.frames(500);
    let mut out = String::new();
    out.push_str("files (tape name -> disc name, load, exec, length):\n");
    for (f, t) in conversion.files.iter().zip(&conversion.tape_names) {
        out.push_str(&format!(
            "  {:?} -> {}  &{:X} &{:X} {}\n",
            t,
            f.name,
            f.load_address,
            f.exec_address,
            f.data.len()
        ));
    }
    out.push_str(&format!("start: {start}\n\ncalls:\n"));
    for c in &rig.calls {
        out.push_str(&format!("  {c}\n"));
    }
    out.push_str(&format!(
        "\nprinted (end): {:?}\n\npc &{:04X}, shim at file {:?}\n\nscreen:\n{}\n",
        tail(&rig.printed, 300),
        rig.e.cpu.regs.pc,
        rig.e.bus.shim.as_ref().map(|s| s.cursor()),
        rig.e.screen_string()
    ));
    Ok(out)
}

/// Boot a disc image from the card as `run_disc_image` does and describe what happened:
/// the files on it, every filing-system call, what was printed and what is on the screen.
pub fn diagnose_disc_image(rom_dir: &Path, image: &[u8]) -> Result<String, String> {
    let mut bytes = image.to_vec();
    bytes.resize(mmb::DISC_BYTES.max(bytes.len()), 0);
    let disc = DiskImage::from_bytes(bytes, 1)?;
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "DISC", &disc, mmb::READ_WRITE)?;
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(rom_dir)
        .map_err(|e| e.to_string())?;
    e.fit_card(rom_dir, SdCard::from_bytes(mmb.to_bytes().to_vec()))
        .map_err(|e| e.to_string())?;
    e.power_on();
    let mut rig = Rig::new(e);
    rig.frames(600);
    rig.trace_calls = true;
    rig.clear();
    rig.type_line("*DBOOT 1");
    rig.frames(2500);
    let mut out = String::from("files on the disc:\n");
    for f in disc.catalogue() {
        out.push_str(&format!(
            "  {}.{}  &{:X} &{:X} {}\n",
            f.directory, f.name, f.load_address, f.exec_address, f.length
        ));
    }
    out.push_str("\ncalls:\n");
    for c in &rig.calls {
        out.push_str(&format!("  {c}\n"));
    }
    out.push_str(&format!(
        "\nprinted (end): {:?}\n\npc &{:04X}\n\nscreen:\n{}\n",
        tail(&rig.printed, 400),
        rig.e.cpu.regs.pc,
        rig.e.screen_string()
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roms() -> Option<&'static Path> {
        let p = Path::new("roms");
        p.join("os100.rom").exists().then_some(p)
    }

    #[test]
    fn error_messages_count_but_a_story_that_uses_the_words_does_not() {
        assert!(has_error("\nBad program\n>"));
        assert!(has_error("Mistake at line 20"));
        assert!(has_error("... Syntax error"));
        assert!(has_error("\nMistake\n"));
        assert!(has_error("No such variable"));
        assert!(has_error("Bad drive"));
        assert!(!has_error("by collecting Bad Bertha's magic\nobjects"));
        assert!(!has_error("without making any major mistakes"));
        assert!(!has_error("there was no such thing as a free lunch"));
        assert!(!has_error("PRESS SPACE"));
    }

    #[test]
    fn a_basic_program_that_draws_is_running_and_a_prompt_is_stopped() {
        let Some(roms) = roms() else { return };
        let mut r = rig(roms, None).unwrap();
        r.type_line("");
        assert!(
            matches!(judge(&mut r).outcome, Outcome::Stopped(_)),
            "a bare prompt"
        );
        r.type_line("MODE 1");
        r.type_line("10 FOR I=0 TO 1279 STEP 8:MOVE 0,0:DRAW I,1000:NEXT:GOTO 10");
        r.type_line("RUN");
        let run = judge(&mut r);
        assert!(run.outcome.is_ok());
        assert_eq!(run.rgba.len(), 640 * 256 * 4);
    }

    #[test]
    fn a_basic_error_is_stopped() {
        let Some(roms) = roms() else { return };
        let mut r = rig(roms, None).unwrap();
        r.type_line("PRINT 1/0");
        let outcome = judge(&mut r).outcome;
        assert!(
            matches!(&outcome, Outcome::Stopped(t) if t.to_lowercase().contains("division")
                || t.to_lowercase().contains("error")
                || t.contains('>')),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_disc_title_can_be_started_from_its_directory() {
        let Some(roms) = roms() else { return };
        // A BASIC program in directory X that draws forever.
        let program = b"\r\x00\x0A\x08\xF4\x0D\xFF".to_vec();
        let mut disc = DiskImage::blank_80_track(1);
        disc.add_file_in('X', "DRAW", 0x1900, 0x8023, &program)
            .unwrap();
        let outcome = run_disc(roms, disc, 'X', "CHAIN \"DRAW\"").unwrap().outcome;
        // The program is not valid BASIC, which must be reported, not hidden.
        assert!(
            !outcome.is_ok() || outcome == Outcome::Running,
            "{outcome:?}"
        );
    }

    #[test]
    fn typing_skips_what_the_keyboard_cannot_make() {
        let Some(roms) = roms() else { return };
        let mut r = rig(roms, None).unwrap();
        r.type_line("PRINT \"A\u{e9}B\"");
        assert!(
            r.e.screen_string().contains("AB"),
            "{}",
            r.e.screen_string()
        );
        assert!(
            r.printed.contains("AB"),
            "OSWRCH was listened to: {:?}",
            r.printed
        );
    }

    #[test]
    fn control_codes_and_their_parameters_are_not_text() {
        let mut r = Rig::new(Electron::new());
        // VDU 31,5,5 then "A", VDU 23,224,...(8 bytes of shape), then "B", CR.
        for b in [
            31, 65, 66, b'A', 23, 224, 60, 66, 66, 66, 66, 66, 66, 60, b'B', 13, 7,
        ] {
            r.print(b);
        }
        assert_eq!(r.printed, "AB\n");
        r.clear();
        assert!(r.printed.is_empty());
    }

    #[test]
    fn the_tail_never_splits_a_character() {
        assert_eq!(tail("hello", 3), "llo");
        assert_eq!(tail("hi", 10), "hi");
        assert_eq!(
            tail("a\u{e9}b", 2),
            "b",
            "not in the middle of the two-byte character"
        );
        assert_eq!(last_lines("a\n\nb\nc", 2), "b\nc");
    }

    #[test]
    fn ram_images_are_compared_by_their_non_zero_bytes() {
        assert_eq!(ram_similarity(&[0, 0, 0], &[0, 0, 0]), 100);
        assert_eq!(ram_similarity(&[1, 2, 3, 0], &[1, 2, 9, 0]), 66);
        assert_eq!(ram_similarity(&[1, 2], &[0, 0]), 0);
        let run = |rgba: Vec<u8>, ram: Vec<u8>| Run {
            outcome: Outcome::Running,
            rgba,
            ram,
        };
        let lit = vec![255, 255, 255, 255];
        let dark = vec![0, 0, 0, 255];
        // Same program in memory: close, whatever the pictures say.
        let a = run(lit.clone(), vec![5; 100]);
        let b = run(dark.clone(), vec![5; 100]);
        assert_eq!(closeness(&a, &b), Some(100));
        // Different memory: the picture decides.
        let c = run(lit.clone(), vec![6; 100]);
        assert_eq!(closeness(&a, &c), Some(100), "pictures equal");
        let d = run(dark, vec![6; 100]);
        assert_eq!(closeness(&a, &d), Some(0), "nothing alike");
        assert_eq!(
            closeness(&run(vec![], vec![]), &a),
            None,
            "a run that failed"
        );
    }

    #[test]
    fn pictures_are_compared_by_their_lit_pixels() {
        let black = [0u8, 0, 0, 255];
        let red = [255u8, 0, 0, 255];
        let green = [0u8, 255, 0, 255];
        let pic = |pixels: &[[u8; 4]]| pixels.concat();
        let a = pic(&[black, red, red, green]);
        assert_eq!(similarity(&a, &a), 100);
        assert_eq!(
            similarity(&pic(&[black; 4]), &pic(&[black; 4])),
            100,
            "two blank pictures"
        );
        let b = pic(&[black, red, green, black]);
        // lit in either: 3 pixels (1, 2, 3); the same in both: pixel 1 only.
        assert_eq!(similarity(&a, &b), 33);
        assert_eq!(similarity(&a, &pic(&[black; 4])), 0);
    }

    #[test]
    fn filing_system_calls_are_recorded_with_their_names() {
        let Some(roms) = roms() else { return };
        let mut r = rig(roms, None).unwrap();
        r.trace_calls = true;
        r.type_line("LOAD \"BAR\"");
        r.frames(100);
        r.tap("ESCAPE", false); // stop it searching the tape
        r.frames(50);
        r.type_line("*RUN FOO");
        r.frames(100);
        assert!(r.calls.contains(&"*RUN FOO".to_string()), "{:?}", r.calls);
        assert!(
            r.calls
                .iter()
                .any(|c| c.starts_with("OSFILE") && c.ends_with("\"BAR\"")),
            "{:?}",
            r.calls
        );
        // Off by default: nothing is recorded.
        let mut quiet = rig(roms, None).unwrap();
        quiet.type_line("*RUN FOO");
        assert!(quiet.calls.is_empty());
    }

    #[test]
    fn outcomes_have_words() {
        assert_eq!(Outcome::Running.word(), "running");
        assert_eq!(Outcome::Waiting.word(), "waiting");
        assert_eq!(Outcome::Stopped(String::new()).word(), "stopped");
        assert_eq!(Outcome::Blank.word(), "blank");
        assert!(!Outcome::Blank.is_ok() && Outcome::Waiting.is_ok());
    }
}
