//! Cassette tape: playback and recording.
//!
//! The Electron stores data on tape at 1200 baud, in the BBC Micro's
//! "Kansas City" style:
//!
//! * a `0` bit is one cycle of a 1200 Hz tone, a `1` bit is two cycles of
//!   2400 Hz, so every bit lasts 833 microseconds;
//! * a byte is sent as a `0` start bit, 8 data bits (least significant first)
//!   and a `1` stop bit;
//! * blocks are preceded by a leader of 2400 Hz.
//!
//! Tapes are loaded from UEF files (the standard emulator tape format), which
//! describe the tape as chunks of carrier tone, data bytes and silence. The
//! player turns those chunks into the signal on the cassette input, as pulses
//! measured in 16 MHz clocks (the ULA's own unit); the recorder collects what
//! the ULA's transmitter sends.

use std::collections::VecDeque;
use std::io::Read;

use serde::{Deserialize, Serialize};

use super::ula::serial::TxEvent;

/// 16 MHz clocks in half a cycle of 2400 Hz, and of 1200 Hz.
const HALF_2400: u32 = 3333;
const HALF_1200: u32 = 6667;
const CLOCKS_PER_SECOND: u64 = 16_000_000;
/// The ULA's clocks per tick of the machine.
const CLOCKS_PER_TICK: u32 = 8;

/// One piece of a tape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TapeChunk {
    /// A tone of 2400 Hz lasting this many cycles.
    Carrier { cycles: u32 },
    /// One data byte (start and stop bits are added when played).
    Byte(u8),
    /// Silence, in microseconds.
    Gap { micros: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TapeImage {
    pub chunks: Vec<TapeChunk>,
}

/// A file found on a tape (see [`TapeImage::catalogue`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeFile {
    pub name: String,
    pub load_address: u32,
    pub exec_address: u32,
    /// Bytes of data, over all its blocks.
    pub length: usize,
    pub blocks: usize,
    /// Was the last block (the one with the "last block" flag) there?
    pub complete: bool,
}

/// The block header after the name: load and execute addresses (4 bytes each),
/// block number (2), data length (2), flags (1), 4 spare bytes, header CRC (2).
const HEADER_SIZE: usize = 19;

/// A file read off a tape, with its contents (see [`TapeImage::files`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeFileData {
    pub name: String,
    pub load_address: u32,
    pub exec_address: u32,
    pub data: Vec<u8>,
    pub blocks: usize,
    /// The four spare bytes of the last block's header. A program can read them back
    /// from the OS's header buffer (`&3CB`), and a few use them as a mark that it was
    /// loaded from its own tape.
    pub spare: [u8; 4],
    /// The block number (2 bytes), data length (2) and flags (1) of the last block's header,
    /// which the OS also keeps in its header buffer (`&3C6` to `&3CA`): a program may test
    /// the flags (`&81`: last block, locked).
    pub last_block: [u8; 5],
    /// Was the last block (the one with the "last block" flag) there?
    pub complete: bool,
}

impl TapeImage {
    /// Parse a UEF file (gzip-compressed or plain).
    pub fn from_uef(file: &[u8]) -> Result<Self, String> {
        let data = if file.starts_with(&[0x1F, 0x8B]) {
            let mut unzipped = Vec::new();
            flate2::read::GzDecoder::new(file)
                .read_to_end(&mut unzipped)
                .map_err(|e| format!("cannot decompress UEF: {e}"))?;
            unzipped
        } else {
            file.to_vec()
        };
        const MAGIC: &[u8] = b"UEF File!\0";
        const HEADER_LEN: usize = MAGIC.len() + 2; // plus minor and major version
        if !data.starts_with(MAGIC) || data.len() < HEADER_LEN {
            return Err("not a UEF file".to_string());
        }
        let mut chunks = Vec::new();
        let mut position = HEADER_LEN;
        while position + 6 <= data.len() {
            let id = u16::from_le_bytes([data[position], data[position + 1]]);
            let length = u32::from_le_bytes(data[position + 2..position + 6].try_into().unwrap());
            let start = position + 6;
            let end = start
                .checked_add(length as usize)
                .filter(|&end| end <= data.len())
                .ok_or("UEF chunk runs past the end of the file")?;
            parse_chunk(id, &data[start..end], &mut chunks);
            position = end;
        }
        Ok(TapeImage { chunks })
    }

    /// Write the tape as an (uncompressed) UEF file.
    pub fn to_uef(&self) -> Vec<u8> {
        let mut file = b"UEF File!\0".to_vec();
        file.extend([10, 0]); // version 0.10
        let mut add_chunk = |id: u16, body: &[u8]| {
            file.extend(id.to_le_bytes());
            file.extend((body.len() as u32).to_le_bytes());
            file.extend(body);
        };
        // Consecutive data bytes go together in one chunk.
        let mut data = Vec::new();
        for chunk in &self.chunks {
            if let TapeChunk::Byte(byte) = chunk {
                data.push(*byte);
                continue;
            }
            if !data.is_empty() {
                add_chunk(0x0100, &std::mem::take(&mut data));
            }
            match chunk {
                TapeChunk::Carrier { cycles } => {
                    let mut left = *cycles;
                    while left > 0 {
                        let part = left.min(0xFFFF);
                        add_chunk(0x0110, &(part as u16).to_le_bytes());
                        left -= part;
                    }
                }
                TapeChunk::Gap { micros } => {
                    let seconds = *micros as f32 / 1e6;
                    add_chunk(0x0116, &seconds.to_le_bytes());
                }
                TapeChunk::Byte(_) => unreachable!("handled above"),
            }
        }
        if !data.is_empty() {
            add_chunk(0x0100, &data);
        }
        file
    }

    /// The files on the tape, from the BBC/Electron block format: a `2A` sync
    /// byte, the file name (up to 10 characters and a zero), load and execute
    /// addresses (4 bytes each), the block number (2), the data length (2),
    /// the flags (1), 4 spare bytes, a 2-byte header CRC, the data, and a
    /// 2-byte data CRC. Bit 7 of the flags marks the last block of a file.
    pub fn catalogue(&self) -> Vec<TapeFile> {
        self.files()
            .into_iter()
            .map(|f| TapeFile {
                name: f.name,
                load_address: f.load_address,
                exec_address: f.exec_address,
                length: f.data.len(),
                blocks: f.blocks,
                complete: f.complete,
            })
            .collect()
    }

    /// The files on the tape with their contents (see [`catalogue`](Self::catalogue)
    /// for the block layout). A file's blocks are joined; the block CRCs are
    /// not checked.
    pub fn files(&self) -> Vec<TapeFileData> {
        let bytes: Vec<u8> = self
            .chunks
            .iter()
            .filter_map(|c| match c {
                TapeChunk::Byte(b) => Some(*b),
                _ => None,
            })
            .collect();
        let mut files: Vec<TapeFileData> = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] != 0x2A {
                at += 1;
                continue;
            }
            let Some(name_end) = bytes[at + 1..].iter().take(11).position(|&b| b == 0) else {
                at += 1;
                continue;
            };
            // A name is bytes, not UTF-8 (some use the high-bit characters): one
            // character per byte.
            let name: String = bytes[at + 1..at + 1 + name_end]
                .iter()
                .map(|&b| b as char)
                .collect();
            let h = at + 1 + name_end + 1; // after the name's zero
            let Some(header) = bytes.get(h..h + HEADER_SIZE) else {
                break;
            };
            let word = |from: usize, n: usize| {
                (0..n).fold(0u32, |acc, i| acc | (header[from + i] as u32) << (8 * i))
            };
            let (load, exec) = (word(0, 4), word(4, 4));
            let (block, length, flags) = (word(8, 2), word(10, 2) as usize, header[12]);
            let spare = [header[13], header[14], header[15], header[16]];
            let last_block = [header[8], header[9], header[10], header[11], header[12]];
            let data_start = h + HEADER_SIZE;
            let end = data_start + length + if length > 0 { 2 } else { 0 };
            let data = bytes.get(data_start..data_start + length).unwrap_or(&[]);
            match files.last_mut() {
                Some(f) if f.name == name && block > 0 && !f.complete => {
                    f.data.extend_from_slice(data);
                    f.blocks += 1;
                    f.spare = spare;
                    f.last_block = last_block;
                    f.complete = flags & 0x80 != 0;
                }
                _ => files.push(TapeFileData {
                    name,
                    load_address: load,
                    exec_address: exec,
                    data: data.to_vec(),
                    blocks: 1,
                    spare,
                    last_block,
                    complete: flags & 0x80 != 0,
                }),
            }
            at = end;
        }
        files
    }
}

/// Add the tape chunks described by one UEF chunk. Chunks we do not need
/// (text, baud rate changes, ...) are ignored.
fn parse_chunk(id: u16, body: &[u8], chunks: &mut Vec<TapeChunk>) {
    let word = |at: usize| {
        body.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    match id {
        // Implicit start/stop bit data: the bytes of a normal block.
        0x0100 => chunks.extend(body.iter().map(|&b| TapeChunk::Byte(b))),
        // Carrier tone.
        0x0110 => {
            if let Some(cycles) = word(0) {
                chunks.push(TapeChunk::Carrier {
                    cycles: cycles as u32,
                });
            }
        }
        // Carrier tone with a dummy byte (0xAA) in the middle.
        0x0111 => {
            if let (Some(before), Some(after)) = (word(0), word(2)) {
                chunks.push(TapeChunk::Carrier {
                    cycles: before as u32,
                });
                chunks.push(TapeChunk::Byte(0xAA));
                chunks.push(TapeChunk::Carrier {
                    cycles: after as u32,
                });
            }
        }
        // Integer gap, in units of 1/(2 x baud) seconds; at 1200 baud 1/2400 s.
        0x0112 => {
            if let Some(units) = word(0) {
                chunks.push(TapeChunk::Gap {
                    micros: (units as u64 * 1_000_000 / 2400) as u32,
                });
            }
        }
        // Floating point gap in seconds.
        0x0116 => {
            if let Some(bytes) = body.get(0..4) {
                let seconds = f32::from_le_bytes(bytes.try_into().unwrap());
                if seconds.is_finite() && seconds >= 0.0 {
                    chunks.push(TapeChunk::Gap {
                        micros: (seconds as f64 * 1e6) as u32,
                    });
                }
            }
        }
        _ => {}
    }
}

/// The tape deck: plays a tape into the cassette input, and records what the
/// ULA sends to the output.
#[derive(Clone, Debug, Default)]
pub struct Tape {
    image: Option<TapeImage>,
    /// The next chunk to turn into pulses.
    next_chunk: usize,
    /// Pulses (clocks high, then clocks low) of the chunk being played.
    pulses: VecDeque<(u32, u32)>,
    /// Cycles of carrier still to play (expanded lazily).
    carrier_left: u32,
    /// The pulse now playing: clocks of high and of low left.
    high_left: u32,
    low_left: u32,
    /// Clocks played so far, for the progress display.
    clocks_played: u64,
    recording: TapeImage,
}

impl Tape {
    pub fn new() -> Self {
        Self::default()
    }

    /// Put a tape in the deck, at the start.
    pub fn insert(&mut self, image: TapeImage) {
        self.image = Some(image);
        self.rewind();
    }

    pub fn eject(&mut self) {
        self.image = None;
        self.rewind();
    }

    pub fn rewind(&mut self) {
        self.next_chunk = 0;
        self.pulses.clear();
        self.carrier_left = 0;
        self.high_left = 0;
        self.low_left = 0;
        self.clocks_played = 0;
    }

    pub fn has_tape(&self) -> bool {
        self.image.is_some()
    }

    pub fn image(&self) -> Option<&TapeImage> {
        self.image.as_ref()
    }

    /// How far through the tape, 0 to 1 (by chunks).
    pub fn progress(&self) -> f32 {
        match &self.image {
            Some(image) if !image.chunks.is_empty() => {
                (self.next_chunk as f32 / image.chunks.len() as f32).min(1.0)
            }
            _ => 0.0,
        }
    }

    pub fn at_end(&self) -> bool {
        self.image.as_ref().is_none_or(|i| {
            self.next_chunk >= i.chunks.len()
                && self.pulses.is_empty()
                && self.carrier_left == 0
                && self.high_left + self.low_left == 0
        })
    }

    pub fn seconds_played(&self) -> f64 {
        self.clocks_played as f64 / CLOCKS_PER_SECOND as f64
    }

    /// The level of the cassette input now: high during the first part of a
    /// pulse, low for the rest and in silence.
    pub fn level(&self) -> bool {
        self.high_left > 0
    }

    /// Play on by one tick of the machine (8 clocks), if the motor runs.
    pub fn advance(&mut self, motor: bool) {
        if !motor || self.image.is_none() {
            return;
        }
        let mut clocks = CLOCKS_PER_TICK;
        while clocks > 0 {
            if self.high_left == 0 && self.low_left == 0 && !self.load_next_pulse() {
                return; // the end of the tape
            }
            // Play the high part of the pulse, then the low part.
            let part = if self.high_left > 0 {
                &mut self.high_left
            } else {
                &mut self.low_left
            };
            let used = (*part).min(clocks);
            *part -= used;
            clocks -= used;
            self.clocks_played += used as u64;
        }
        // If a pulse ended exactly on the tick, start the next one now, so
        // that `level` does not show a one-tick glitch between pulses.
        if self.high_left == 0 && self.low_left == 0 {
            self.load_next_pulse();
        }
    }

    fn load_next_pulse(&mut self) -> bool {
        loop {
            if let Some((high, low)) = self.pulses.pop_front() {
                (self.high_left, self.low_left) = (high, low);
                return true;
            }
            if self.carrier_left > 0 {
                self.carrier_left -= 1;
                (self.high_left, self.low_left) = (HALF_2400, HALF_2400);
                return true;
            }
            let Some(chunk) = self
                .image
                .as_ref()
                .and_then(|i| i.chunks.get(self.next_chunk))
                .copied()
            else {
                return false;
            };
            self.next_chunk += 1;
            match chunk {
                TapeChunk::Carrier { cycles } => self.carrier_left = cycles,
                TapeChunk::Gap { micros } => {
                    self.pulses
                        .push_back((0, (micros as u64 * 16).min(u32::MAX as u64) as u32));
                }
                TapeChunk::Byte(byte) => {
                    let mut bit = |one: bool| {
                        if one {
                            self.pulses.push_back((HALF_2400, HALF_2400));
                            self.pulses.push_back((HALF_2400, HALF_2400));
                        } else {
                            self.pulses.push_back((HALF_1200, HALF_1200));
                        }
                    };
                    bit(false); // start
                    for i in 0..8 {
                        bit(byte >> i & 1 != 0);
                    }
                    bit(true); // stop
                }
            }
        }
    }

    /// Record what the ULA's transmitter sent.
    pub fn record(&mut self, event: TxEvent) {
        match event {
            TxEvent::Tone { cycles } => match self.recording.chunks.last_mut() {
                Some(TapeChunk::Carrier { cycles: c }) => *c += cycles,
                _ => self.recording.chunks.push(TapeChunk::Carrier { cycles }),
            },
            TxEvent::Byte(byte) => self.recording.chunks.push(TapeChunk::Byte(byte)),
        }
    }

    pub fn recorded(&self) -> &TapeImage {
        &self.recording
    }

    pub fn take_recording(&mut self) -> TapeImage {
        std::mem::take(&mut self.recording)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Play a tape to the end, returning the lengths in clocks of each high
    /// and low stretch of the signal.
    fn play_out(image: TapeImage) -> Vec<(bool, u32)> {
        let mut tape = Tape::new();
        tape.insert(image);
        let mut runs: Vec<(bool, u32)> = Vec::new();
        tape.advance(true); // the first pulse is only loaded once the tape starts
        while !tape.at_end() {
            let level = tape.level();
            match runs.last_mut() {
                Some((l, n)) if *l == level => *n += 8,
                _ => runs.push((level, 8)),
            }
            tape.advance(true);
        }
        runs
    }

    #[test]
    fn a_carrier_is_cycles_of_2400_hz() {
        let runs = play_out(TapeImage {
            chunks: vec![TapeChunk::Carrier { cycles: 10 }],
        });
        // 10 cycles = 10 highs and 10 lows (the last low runs to the end of the tape).
        assert_eq!(runs.len(), 20);
        for (_, clocks) in &runs {
            assert!((3320..=3345).contains(clocks), "{clocks} clocks");
        }
    }

    #[test]
    fn a_zero_bit_is_one_slow_cycle_and_a_one_bit_two_fast_ones() {
        // The byte 0x01: start 0, then bit0 = 1, bits 1-7 = 0, then stop 1.
        let runs = play_out(TapeImage {
            chunks: vec![TapeChunk::Byte(0x01)],
        });
        let highs: Vec<u32> = runs.iter().filter(|(l, _)| *l).map(|(_, n)| *n).collect();
        let long = highs.iter().filter(|&&n| n > 5000).count();
        let short = highs.iter().filter(|&&n| n <= 5000).count();
        // 8 zero bits (the start bit and bits 1-7) are long pulses; the
        // 1 bits (bit 0 and the stop bit) are two short pulses each.
        assert_eq!((long, short), (8, 4));
    }

    #[test]
    fn a_gap_is_silence_and_the_tape_stops_at_the_end() {
        let mut tape = Tape::new();
        tape.insert(TapeImage {
            chunks: vec![TapeChunk::Gap { micros: 1000 }],
        });
        let mut ticks = 0;
        while !tape.at_end() {
            assert!(!tape.level(), "silence is low");
            tape.advance(true);
            ticks += 1;
        }
        assert_eq!(ticks, 2000, "1 ms is 16,000 clocks = 2000 ticks");
        assert!((tape.seconds_played() - 0.001).abs() < 1e-9);
    }

    #[test]
    fn the_tape_only_moves_while_the_motor_runs() {
        let mut tape = Tape::new();
        tape.insert(TapeImage {
            chunks: vec![TapeChunk::Carrier { cycles: 5 }],
        });
        for _ in 0..1000 {
            tape.advance(false);
        }
        assert_eq!(tape.progress(), 0.0);
        assert!(!tape.at_end());
        tape.advance(true);
        assert!(tape.progress() > 0.0);
        let empty = Tape::new();
        assert!(empty.at_end() && !empty.has_tape() && !empty.level());
    }

    #[test]
    fn rewind_and_eject() {
        let mut tape = Tape::new();
        tape.insert(TapeImage {
            chunks: vec![TapeChunk::Byte(0x55); 3],
        });
        while !tape.at_end() {
            tape.advance(true);
        }
        assert_eq!(tape.progress(), 1.0);
        tape.rewind();
        assert_eq!(tape.progress(), 0.0);
        assert!(!tape.at_end());
        tape.eject();
        assert!(!tape.has_tape() && tape.image().is_none());
    }

    #[test]
    fn uef_round_trip() {
        let image = TapeImage {
            chunks: vec![
                TapeChunk::Carrier { cycles: 100 },
                TapeChunk::Byte(0x2A),
                TapeChunk::Byte(0x00),
                TapeChunk::Gap { micros: 500_000 },
                TapeChunk::Carrier { cycles: 70_000 },
                TapeChunk::Byte(0xFF),
            ],
        };
        let back = TapeImage::from_uef(&image.to_uef()).unwrap();
        // The long carrier is split in two (a chunk holds at most 65535 cycles).
        assert_eq!(back.chunks[..4], image.chunks[..4]);
        assert_eq!(back.chunks[4], TapeChunk::Carrier { cycles: 65535 });
        assert_eq!(
            back.chunks[5],
            TapeChunk::Carrier {
                cycles: 70_000 - 65535
            }
        );
        assert_eq!(back.chunks[6], TapeChunk::Byte(0xFF));
    }

    fn uef(chunks: &[(u16, &[u8])]) -> Vec<u8> {
        let mut file = b"UEF File!\0".to_vec();
        file.extend([10, 0]);
        for (id, body) in chunks {
            file.extend(id.to_le_bytes());
            file.extend((body.len() as u32).to_le_bytes());
            file.extend(*body);
        }
        file
    }

    #[test]
    fn uef_chunks_are_understood() {
        let file = uef(&[
            (0x0000, b"a text chunk"),
            (0x0110, &[0x10, 0x00]),
            (0x0111, &[0x02, 0x00, 0x03, 0x00]),
            (0x0100, &[1, 2, 3]),
            (0x0112, &[0x60, 0x09]), // 2400 units = 1 s at 1200 baud
            (0x0116, &0.25f32.to_le_bytes()),
            (0x0116, &f32::NAN.to_le_bytes()),
            (0x0117, &[0x58, 0x02]), // baud rate: ignored
        ]);
        let image = TapeImage::from_uef(&file).unwrap();
        assert_eq!(
            image.chunks,
            [
                TapeChunk::Carrier { cycles: 16 },
                TapeChunk::Carrier { cycles: 2 },
                TapeChunk::Byte(0xAA),
                TapeChunk::Carrier { cycles: 3 },
                TapeChunk::Byte(1),
                TapeChunk::Byte(2),
                TapeChunk::Byte(3),
                TapeChunk::Gap { micros: 1_000_000 },
                TapeChunk::Gap { micros: 250_000 },
            ]
        );
    }

    #[test]
    fn bad_uef_files_are_errors_not_panics() {
        assert!(TapeImage::from_uef(b"nonsense").is_err());
        assert!(TapeImage::from_uef(b"UEF File!\0").is_err());
        let mut truncated = uef(&[(0x0100, &[1, 2, 3, 4])]);
        truncated.truncate(truncated.len() - 2);
        assert!(TapeImage::from_uef(&truncated).is_err());
        assert!(
            TapeImage::from_uef(&[0x1F, 0x8B, 0, 0]).is_err(),
            "bad gzip"
        );
    }

    #[test]
    fn gzipped_uef_files_load() {
        use std::io::Write;
        let plain = uef(&[(0x0100, &[9, 8, 7])]);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&plain).unwrap();
        let image = TapeImage::from_uef(&encoder.finish().unwrap()).unwrap();
        assert_eq!(image.chunks.len(), 3);
    }

    /// The bytes of one tape block, as the OS writes them.
    fn block(name: &str, load: u32, exec: u32, number: u16, data: &[u8], last: bool) -> Vec<u8> {
        let mut b = vec![0x2A];
        b.extend(name.bytes());
        b.push(0);
        b.extend(load.to_le_bytes());
        b.extend(exec.to_le_bytes());
        b.extend(number.to_le_bytes());
        b.extend((data.len() as u16).to_le_bytes());
        b.push(if last { 0x80 } else { 0 });
        b.extend([0; 4]); // spare
        b.extend([0xAA, 0xBB]); // header CRC (not checked)
        b.extend(data);
        if !data.is_empty() {
            b.extend([0xCC, 0xDD]); // data CRC
        }
        b
    }

    fn image_of(bytes: Vec<u8>) -> TapeImage {
        TapeImage {
            chunks: bytes.into_iter().map(TapeChunk::Byte).collect(),
        }
    }

    #[test]
    fn the_catalogue_lists_files_and_joins_their_blocks() {
        let mut bytes = block("HELLO", 0x1900, 0x8023, 0, &[1; 256], false);
        bytes.extend(block("HELLO", 0x1A00, 0x8023, 1, &[2; 44], true));
        bytes.extend(block("OTHER", 0xE00, 0xE00, 0, &[3; 10], true));
        let files = image_of(bytes).catalogue();
        assert_eq!(
            files,
            [
                TapeFile {
                    name: "HELLO".into(),
                    load_address: 0x1900,
                    exec_address: 0x8023,
                    length: 300,
                    blocks: 2,
                    complete: true
                },
                TapeFile {
                    name: "OTHER".into(),
                    load_address: 0xE00,
                    exec_address: 0xE00,
                    length: 10,
                    blocks: 1,
                    complete: true
                },
            ]
        );
    }

    #[test]
    fn the_catalogue_copes_with_junk_and_truncation() {
        assert!(image_of(vec![0, 1, 2, 3]).catalogue().is_empty());
        assert!(
            image_of(vec![0x2A, b'A', b'B']).catalogue().is_empty(),
            "no name end"
        );
        let mut cut = block("X", 0, 0, 0, &[5; 20], true);
        cut.truncate(10);
        assert!(image_of(cut).catalogue().is_empty(), "header cut short");
        let mut noise = vec![0x2A; 40];
        noise.extend(block("Y", 1, 2, 0, &[], true));
        assert_eq!(
            image_of(noise).catalogue().len(),
            1,
            "finds the real block after noise"
        );
    }

    #[test]
    fn recording_collects_tone_and_bytes_and_merges_adjacent_tone() {
        let mut tape = Tape::new();
        tape.record(TxEvent::Tone { cycles: 10 });
        tape.record(TxEvent::Tone { cycles: 5 });
        tape.record(TxEvent::Byte(0x2A));
        tape.record(TxEvent::Tone { cycles: 3 });
        assert_eq!(
            tape.recorded().chunks,
            [
                TapeChunk::Carrier { cycles: 15 },
                TapeChunk::Byte(0x2A),
                TapeChunk::Carrier { cycles: 3 }
            ]
        );
        let taken = tape.take_recording();
        assert_eq!(taken.chunks.len(), 3);
        assert!(tape.recorded().chunks.is_empty());
    }
}
