//! An SD card in SPI mode, and the Plus 1 printer port wired to it the way the
//! MMFS ROM's Electron build (`MMFS/E/`) expects.
//!
//! The wiring (from MMFS's `MMC_ElkPlus1.asm`): a write to `&FC71` drives the
//! card, bit 0 being MOSI and bit 1 SCK; a read of `&FC72` returns MISO in
//! bit 7 (the printer's "Ack" input). The ROM bit-bangs: for every bit it
//! writes the data with the clock low, then with the clock high (the card
//! samples MOSI on the rising edge), and reads MISO after the rising edge.
//! The card changes MISO on the falling edge, as SPI mode 0 does.
//!
//! The card is a plain SDHC card (block addressing, 512-byte blocks) whose
//! contents are an MMB, raw: MMFS treats a card with no FAT as one whose
//! sector 0 is the start of the image.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const BLOCK: usize = 512;

/// Where the card's blocks live.
pub enum Backing {
    /// In memory only (nothing is saved).
    Memory(Vec<u8>),
    /// A file, written in place. The first write copies the original to
    /// `NAME.bak` beside it, if there is not one already.
    File {
        file: File,
        path: PathBuf,
        backed_up: bool,
    },
}

impl Backing {
    pub fn open(path: &Path) -> Result<Backing, String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Backing::File {
            file,
            path: path.to_path_buf(),
            backed_up: false,
        })
    }

    /// Read block `n`; anything past the end of the data is zero.
    fn read(&mut self, n: u64) -> [u8; BLOCK] {
        let mut block = [0u8; BLOCK];
        let at = n * BLOCK as u64;
        match self {
            Backing::Memory(bytes) => {
                if let Some(rest) = bytes.get(at as usize..) {
                    let len = rest.len().min(BLOCK);
                    block[..len].copy_from_slice(&rest[..len]);
                }
            }
            Backing::File { file, .. } => {
                if file.seek(SeekFrom::Start(at)).is_ok() {
                    let mut filled = 0;
                    while filled < BLOCK {
                        match file.read(&mut block[filled..]) {
                            Ok(0) | Err(_) => break,
                            Ok(k) => filled += k,
                        }
                    }
                }
            }
        }
        block
    }

    /// Write block `n`. Returns false if it could not be written.
    fn write(&mut self, n: u64, block: &[u8; BLOCK]) -> bool {
        let at = n * BLOCK as u64;
        match self {
            Backing::Memory(bytes) => {
                let end = at as usize + BLOCK;
                if bytes.len() < end {
                    bytes.resize(end, 0);
                }
                bytes[at as usize..end].copy_from_slice(block);
                true
            }
            Backing::File {
                file,
                path,
                backed_up,
            } => {
                if !*backed_up {
                    *backed_up = true;
                    let backup = path.with_extension("mmb.bak");
                    if !backup.exists() {
                        let _ = std::fs::copy(&*path, backup);
                    }
                }
                file.seek(SeekFrom::Start(at)).is_ok()
                    && file.write_all(block).is_ok()
                    && file.flush().is_ok()
            }
        }
    }
}

/// An SD card in SPI mode: bytes in, bytes out.
pub struct SdCard {
    backing: Backing,
    /// Bytes still to be sent to the host, in order.
    out: VecDeque<u8>,
    /// The command being received (up to 6 bytes), once its start byte is seen.
    command: Vec<u8>,
    /// Receiving a block to write: the block number, and what has arrived.
    write: Option<(u64, Vec<u8>)>,
    idle: bool,
    /// The next application command (after `CMD55`).
    app_command: bool,
    /// How many times `ACMD41` has been asked (the card says "busy" the first time).
    init_asks: u32,
    /// Command numbers the card did not know (for tests and diagnostics).
    pub unknown_commands: Vec<u8>,
    /// Blocks read and written (for tests and diagnostics).
    pub blocks_read: u64,
    pub blocks_written: u64,
}

/// An illegal-command R1.
const R1_ILLEGAL: u8 = 0x04;
const R1_IDLE: u8 = 0x01;

impl SdCard {
    pub fn new(backing: Backing) -> SdCard {
        SdCard {
            backing,
            out: VecDeque::new(),
            command: Vec::new(),
            write: None,
            idle: false,
            app_command: false,
            init_asks: 0,
            unknown_commands: Vec::new(),
            blocks_read: 0,
            blocks_written: 0,
        }
    }

    /// A card whose contents are `bytes`, kept in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> SdCard {
        SdCard::new(Backing::Memory(bytes))
    }

    /// The bytes of an in-memory card (empty for a file-backed one).
    pub fn memory(&self) -> &[u8] {
        match &self.backing {
            Backing::Memory(b) => b,
            Backing::File { .. } => &[],
        }
    }

    /// `len` bytes of the card's contents from byte `offset` (zeros past the end).
    pub fn read_bytes(&mut self, offset: u64, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut at = offset;
        while out.len() < len {
            let block = self.backing.read(at / BLOCK as u64);
            let start = (at % BLOCK as u64) as usize;
            let take = (BLOCK - start).min(len - out.len());
            out.extend_from_slice(&block[start..start + take]);
            at += take as u64;
        }
        out
    }

    /// One byte exchange: the host has sent `mosi`; the return value is what
    /// the card will send **in the next transfer** (a card cannot answer a byte
    /// in the same transfer it receives it).
    pub fn exchange(&mut self, mosi: u8) -> u8 {
        if self.write.is_some() {
            self.receive_block_byte(mosi);
        } else if !self.command.is_empty() || mosi & 0xC0 == 0x40 {
            self.command.push(mosi);
            if self.command.len() == 6 {
                let command = std::mem::take(&mut self.command);
                self.run(
                    command[0] & 0x3F,
                    [command[1], command[2], command[3], command[4]],
                );
            }
        }
        // Anything the host sends while the card is sending is ignored.
        self.out.pop_front().unwrap_or(0xFF)
    }

    fn respond(&mut self, bytes: &[u8]) {
        self.out.extend(bytes.iter().copied());
    }

    fn run(&mut self, command: u8, arg: [u8; 4]) {
        let app = std::mem::take(&mut self.app_command);
        let arg = u32::from_be_bytes(arg);
        let r1 = if self.idle { R1_IDLE } else { 0 };
        match (app, command) {
            (_, 0) => {
                self.idle = true;
                self.init_asks = 0;
                self.respond(&[R1_IDLE]);
            }
            // Send interface condition: a version 2 card echoes the voltage and pattern.
            (_, 8) => self.respond(&[R1_IDLE, 0, 0, 0x01, arg as u8]),
            (_, 55) => {
                self.app_command = true;
                self.respond(&[r1]);
            }
            // Start initialisation: busy (idle) once, then ready.
            (true, 41) => {
                self.init_asks += 1;
                if self.init_asks > 1 {
                    self.idle = false;
                }
                self.respond(&[if self.idle { R1_IDLE } else { 0 }]);
            }
            // Read the operation conditions register: powered up, high capacity.
            (_, 58) => self.respond(&[r1, 0xC0, 0xFF, 0x80, 0x00]),
            // Set block length: a high-capacity card ignores it.
            (_, 16) => self.respond(&[r1]),
            // Send the card identification: 16 bytes in a data block.
            (_, 10) => {
                let cid: [u8; 16] = *b"\x03EMUSDHC\x10\x00\x00\x00\x01\x01\x23\x01";
                self.respond(&[0, 0xFF, 0xFE]);
                self.respond(&cid);
                self.respond(&[0x5A, 0xA5]);
            }
            (_, 12) => self.respond(&[0]),
            (_, 17) => {
                let block = self.backing.read(arg as u64);
                self.blocks_read += 1;
                self.respond(&[0, 0xFF, 0xFE]);
                self.respond(&block);
                self.respond(&[0, 0]); // CRC (not checked in SPI mode by the ROM)
            }
            (_, 24) => {
                self.respond(&[0]);
                self.write = Some((arg as u64, Vec::new()));
            }
            _ => {
                self.unknown_commands.push(command);
                self.respond(&[R1_ILLEGAL]);
            }
        }
    }

    /// A byte of a block being written: ignore filler until the `&FE` token,
    /// then take the data, then two CRC bytes.
    fn receive_block_byte(&mut self, byte: u8) {
        let Some((block, data)) = self.write.as_mut() else {
            return;
        };
        if data.is_empty() && byte != 0xFE {
            return; // waiting for the data token
        }
        data.push(byte);
        // The token, 512 data bytes and 2 CRC bytes.
        if data.len() == 1 + BLOCK + 2 {
            let n = *block;
            let mut bytes = [0u8; BLOCK];
            bytes.copy_from_slice(&data[1..1 + BLOCK]);
            self.write = None;
            let ok = self.backing.write(n, &bytes);
            self.blocks_written += 1;
            // Data response (accepted &05, or write error &0D), then a little
            // busy time (zeros), then idle.
            self.respond(&[if ok { 0x05 } else { 0x0D }, 0x00, 0x00, 0xFF]);
        }
    }
}

/// The two printer-port lines the card uses.
const MOSI: u8 = 0x01;
const SCK: u8 = 0x02;

/// The SPI bus on the Plus 1's printer port, with a card on it.
///
/// The card is clocked by the host. Which bit of a byte is on MISO is decided by
/// how many clock pulses of the byte have gone by, so the bus stays in step
/// whatever the clock and the data were doing when the program started.
pub struct Mmc {
    pub card: SdCard,
    sck: bool,
    shift_in: u8,
    /// Clock pulses (rising edges) of the byte in progress.
    bits_in: u8,
    /// The byte on its way out to the host (the card's answer to the previous
    /// byte it received).
    out_byte: u8,
    miso: bool,
}

impl Mmc {
    pub fn new(card: SdCard) -> Mmc {
        Mmc {
            card,
            sck: false,
            shift_in: 0,
            bits_in: 0,
            out_byte: 0xFF,
            miso: true,
        }
    }

    /// A write to `&FC71`.
    pub fn write(&mut self, value: u8) {
        let sck = value & SCK != 0;
        if sck && !self.sck {
            // Rising edge: the card takes MOSI.
            self.shift_in = self.shift_in << 1 | (value & MOSI);
            self.bits_in += 1;
            if self.bits_in == 8 {
                self.out_byte = self.card.exchange(self.shift_in);
                self.bits_in = 0;
            }
        } else if !sck && self.sck {
            // Falling edge: the card puts the next bit on MISO, ready for the
            // rising edge.
            self.miso = self.out_byte & (0x80 >> self.bits_in) != 0;
        }
        self.sck = sck;
    }

    /// Bit 7 of a read of `&FC72`: MISO.
    pub fn miso(&self) -> bool {
        self.miso
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clock one byte out of the host and one in, the way MMFS does (data with
    /// the clock low, then high, MISO read after the rising edge).
    fn transfer(m: &mut Mmc, byte: u8) -> u8 {
        let mut got = 0;
        for bit in (0..8).rev() {
            let mosi = (byte >> bit) & 1;
            m.write(mosi); // clock low
            m.write(mosi | SCK); // clock high
            got = got << 1 | m.miso() as u8;
        }
        got
    }

    fn command(m: &mut Mmc, cmd: u8, arg: u32, crc: u8) -> u8 {
        transfer(m, 0xFF);
        transfer(m, 0x40 | cmd);
        for b in arg.to_be_bytes() {
            transfer(m, b);
        }
        transfer(m, crc);
        // Poll for the response like MMFS does: the first byte with the top bit clear.
        for _ in 0..8 {
            let r = transfer(m, 0xFF);
            if r & 0x80 == 0 {
                return r;
            }
        }
        0xFF
    }

    fn card_with_blocks() -> Mmc {
        let mut data = vec![0u8; 4 * BLOCK];
        for (i, b) in data.iter_mut().enumerate() {
            *b = ((i / BLOCK) as u8 * 16).wrapping_add((i % 251) as u8);
        }
        Mmc::new(SdCard::from_bytes(data))
    }

    #[test]
    fn the_start_up_sequence_mmfs_uses() {
        let mut m = card_with_blocks();
        for _ in 0..10 {
            transfer(&mut m, 0xFF); // 80 clocks
        }
        assert_eq!(command(&mut m, 0, 0, 0x95), 0x01, "CMD0: idle");
        assert_eq!(
            command(&mut m, 8, 0x1AA, 0x87),
            0x01,
            "CMD8: a version 2 card"
        );
        let echo: Vec<u8> = (0..4).map(|_| transfer(&mut m, 0xFF)).collect();
        assert_eq!(echo, [0, 0, 1, 0xAA], "the voltage and pattern come back");
        // ACMD41 until ready.
        let mut asks = 0;
        loop {
            command(&mut m, 55, 0, 0xFF);
            let r = command(&mut m, 41, 0x4000_0000, 0xFF);
            asks += 1;
            if r == 0 {
                break;
            }
            assert_eq!(r, 1);
            assert!(asks < 10);
        }
        assert_eq!(asks, 2, "busy once, then ready");
        assert_eq!(command(&mut m, 58, 0, 0xFF), 0);
        let ocr: Vec<u8> = (0..4).map(|_| transfer(&mut m, 0xFF)).collect();
        assert_eq!(ocr[0] & 0x40, 0x40, "high capacity: block addressing");
        assert_eq!(command(&mut m, 16, 512, 0xFF), 0, "block length");
        assert!(m.card.unknown_commands.is_empty());
    }

    #[test]
    fn a_block_is_read_after_the_data_token() {
        let mut m = card_with_blocks();
        assert_eq!(command(&mut m, 17, 2, 0xFF), 0);
        let mut token = 0;
        for _ in 0..8 {
            token = transfer(&mut m, 0xFF);
            if token == 0xFE {
                break;
            }
        }
        assert_eq!(token, 0xFE);
        let block: Vec<u8> = (0..BLOCK).map(|_| transfer(&mut m, 0xFF)).collect();
        let expected: Vec<u8> = (0..BLOCK)
            .map(|i| 32u8.wrapping_add(((2 * BLOCK + i) % 251) as u8))
            .collect();
        assert_eq!(block, expected);
        transfer(&mut m, 0xFF);
        transfer(&mut m, 0xFF); // the CRC
        assert_eq!(transfer(&mut m, 0xFF), 0xFF, "idle again");
        assert_eq!(m.card.blocks_read, 1);
    }

    #[test]
    fn a_block_beyond_the_data_reads_as_zeros() {
        let mut m = card_with_blocks();
        command(&mut m, 17, 100, 0xFF);
        while transfer(&mut m, 0xFF) != 0xFE {}
        assert!((0..BLOCK).all(|_| transfer(&mut m, 0xFF) == 0));
    }

    #[test]
    fn a_block_is_written_and_acknowledged_and_can_be_read_back() {
        let mut m = card_with_blocks();
        assert_eq!(command(&mut m, 24, 1, 0xFF), 0);
        transfer(&mut m, 0xFF);
        transfer(&mut m, 0xFF);
        transfer(&mut m, 0xFE);
        for i in 0..BLOCK {
            transfer(&mut m, (i % 7) as u8 + 1);
        }
        transfer(&mut m, 0xFF);
        transfer(&mut m, 0xFF); // CRC
        let mut response = 0xFF;
        for _ in 0..4 {
            response = transfer(&mut m, 0xFF);
            if response & 0x1F != 0x1F {
                break;
            }
        }
        assert_eq!(response & 0x1F, 5, "data accepted");
        while transfer(&mut m, 0xFF) != 0xFF {} // busy ends
        assert_eq!(m.card.blocks_written, 1);
        assert_eq!(&m.card.memory()[BLOCK..BLOCK + 4], &[1, 2, 3, 4]);
        assert_eq!(m.card.memory()[0], 0, "the block before is untouched");
        command(&mut m, 17, 1, 0xFF);
        while transfer(&mut m, 0xFF) != 0xFE {}
        assert_eq!(transfer(&mut m, 0xFF), 1);
    }

    #[test]
    fn unknown_commands_are_answered_as_illegal_and_remembered() {
        let mut m = card_with_blocks();
        assert_eq!(command(&mut m, 33, 0, 0xFF), 0x04);
        assert_eq!(m.card.unknown_commands, [33]);
    }

    #[test]
    fn the_cid_is_a_data_block_of_16_bytes_and_a_crc() {
        let mut m = card_with_blocks();
        assert_eq!(command(&mut m, 10, 0, 0xFF), 0);
        while transfer(&mut m, 0xFF) != 0xFE {}
        let cid: Vec<u8> = (0..16).map(|_| transfer(&mut m, 0xFF)).collect();
        assert_eq!(cid[1..4], *b"EMU");
        assert_eq!(transfer(&mut m, 0xFF), 0x5A);
        assert_eq!(transfer(&mut m, 0xFF), 0xA5);
    }

    #[test]
    fn bytes_can_be_read_from_anywhere_on_the_card() {
        let data: Vec<u8> = (0..1500u32).map(|i| (i % 251) as u8).collect();
        let mut card = SdCard::from_bytes(data.clone());
        assert_eq!(card.read_bytes(0, 10), &data[..10]);
        assert_eq!(
            card.read_bytes(500, 100),
            &data[500..600],
            "across a block boundary"
        );
        let past = card.read_bytes(1490, 40);
        assert_eq!(&past[..10], &data[1490..1500]);
        assert!(past[10..].iter().all(|&b| b == 0), "zeros past the end");
    }

    #[test]
    fn the_bus_only_acts_on_clock_edges() {
        let mut m = card_with_blocks();
        // Data changes with the clock steady do nothing.
        for v in [0, 1, 0, 1, 1, 0] {
            m.write(v);
        }
        assert_eq!(m.bits_in, 0);
        assert!(m.miso(), "MISO idles high");
        // Eight clocks make one byte; the byte count restarts.
        assert_eq!(transfer(&mut m, 0xFF), 0xFF);
        assert_eq!(m.bits_in, 0);
    }

    #[test]
    fn a_file_backed_card_writes_in_place_and_backs_up_the_original_once() {
        let dir = std::env::temp_dir().join(format!("electron-mmc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("card.mmb");
        std::fs::write(&path, vec![7u8; 2 * BLOCK]).unwrap();
        let mut card = SdCard::new(Backing::open(&path).unwrap());
        let mut block = [0u8; BLOCK];
        block[0] = 99;
        assert!(card.backing.write(1, &block));
        assert!(card.backing.write(0, &block));
        let after = std::fs::read(&path).unwrap();
        assert_eq!((after[0], after[BLOCK], after[BLOCK + 1]), (99, 99, 0));
        let backup = std::fs::read(dir.join("card.mmb.bak")).unwrap();
        assert!(
            backup.iter().all(|&b| b == 7),
            "the original, copied before the first write"
        );
        assert_eq!(card.backing.read(1)[0], 99);
        assert_eq!(card.backing.read(40), [0u8; BLOCK], "past the end");
        assert!(Backing::open(&dir.join("missing")).is_err());
    }
}
