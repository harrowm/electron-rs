//! The CPU's view of the Electron: every access is timed by the ULA.
//!
//! [`ElectronBus`] implements the CPU's [`Bus`] trait. On each access it
//! asks [`access_cost`] how long the ULA holds the CPU's clock, advances the
//! rest of the machine by that many ticks, and then does the access. So the
//! CPU drives the clock, and everything stays in lock-step, as in atom-rs, but
//! the time an access takes is decided by the ULA and not fixed at one cycle.

use m6502::Bus;

use super::debug::Debugger;
use super::expansion::{Plus1, Plus3};
use super::keyboard::Keyboard;
use super::memory::{Memory, Region};
use super::sdcard::Mmc;
use super::sound::Sampler;
use super::tape::Tape;
use super::tapeshim::TapeShim;
use super::timing::access_cost;
use super::ula::Ula;

pub struct ElectronBus {
    pub memory: Memory,
    pub ula: Ula,
    pub keyboard: Keyboard,
    /// The cassette deck.
    pub tape: Tape,
    /// The Plus 1 (joysticks, printer, cartridges), if fitted.
    pub plus1: Option<Plus1>,
    /// The Plus 3 (floppy disks), if fitted.
    pub plus3: Option<Plus3>,
    /// An SD card on the Plus 1's printer port (see [`super::sdcard`]).
    pub mmc: Option<Mmc>,
    /// Answers a title's tape-style requests from its disc (see [`super::tapeshim`]).
    pub shim: Option<TapeShim>,
    /// The directory letter the menu last wrote to `&FC9E` (see [`SHIM_DIR_PORT`]).
    pub shim_dir: u8,
    /// Did the card put the tape in the cassette deck (a tape-backed title)?
    pub card_tape: bool,
    /// The high byte of the disc number last written to `&FC9D` (a card has up to 510).
    pub shim_disc_high: u8,
    /// The speaker, turned into audio samples (off until a sound card wants them).
    pub sampler: Sampler,
    /// Machine time in ticks (2 MHz cycles) since power-on. This, not the
    /// CPU's cycle count, is the clock.
    pub ticks: u64,
    /// Breakpoints and watchpoints.
    pub debug: Debugger,
    /// Hold IRQ low from outside (the debugger's button, expansion devices).
    pub external_irq: bool,
    /// A falling edge on NMI is waiting to be seen by the CPU.
    pub nmi_edge: bool,
}

impl Default for ElectronBus {
    fn default() -> Self {
        Self::new()
    }
}

impl ElectronBus {
    pub fn new() -> Self {
        ElectronBus {
            memory: Memory::new(),
            ula: Ula::power_on(),
            keyboard: Keyboard::default(),
            tape: Tape::new(),
            plus1: None,
            plus3: None,
            mmc: None,
            shim: None,
            shim_dir: b'$',
            card_tape: false,
            shim_disc_high: 0,
            sampler: Sampler::new(super::electron::CLOCK_HZ, 44_100.0),
            ticks: 0,
            debug: Debugger::default(),
            external_irq: false,
            nmi_edge: false,
        }
    }

    /// Hold the CPU's clock as the ULA does for an access to `region`, and
    /// advance the machine by that long.
    fn wait_for(&mut self, region: Region) {
        let start = self.ticks;
        let mode = self.ula.mode;
        let raster = self.ula.raster;
        let cost = access_cost(region.access_kind(), start, |at| {
            raster.contended_after(at - start, mode)
        });
        for i in 0..cost as u64 {
            let cas_in = self.tape.level();
            let out = self.ula.tick_io(&self.memory.ram[..], cas_in);
            self.tape.advance(self.ula.motor);
            self.sampler.tick(out.serial.speaker_high as f32 / 8.0);
            if let Some(event) = out.serial.tx {
                self.tape.record(event);
            }
            if let Some(plus1) = &mut self.plus1 {
                plus1.tick();
            }
            // The disk controller runs on a 1 MHz clock: every other tick.
            if let Some(plus3) = &mut self.plus3
                && (start + i).is_multiple_of(2)
                && plus3.tick()
            {
                self.nmi_edge = true;
            }
        }
        self.ticks += cost as u64;
    }

    /// Write to RAM without time passing, for the debugger. Returns false (and
    /// does nothing) if the address is not RAM.
    pub fn poke(&mut self, addr: u16, value: u8) -> bool {
        let is_ram = addr < 0x8000;
        if is_ram {
            self.memory.ram[addr as usize] = value;
        }
        is_ram
    }

    /// The byte at `addr`, with no time passing and no side effects.
    pub fn peek(&self, addr: u16) -> u8 {
        match Region::of(addr, self.ula.rom_page) {
            Region::Ram => self.memory.ram[addr as usize],
            Region::Keyboard => self.keyboard.read(addr),
            region @ (Region::Os | Region::PagedRom(_)) => {
                self.memory.read_rom(region, addr).unwrap_or(open_bus(addr))
            }
            Region::Sheila => match addr & 0xF {
                0 => self.ula.interrupts.peek_status(),
                4 => self.ula.data_shift,
                _ => open_bus(addr),
            },
            Region::Fred => {
                let plus1 = self.plus1.as_ref().and_then(|p| p.peek(addr));
                match (&self.mmc, addr) {
                    (Some(mmc), 0xFC72) => {
                        plus1.unwrap_or(open_bus(addr)) & 0x7F | (mmc.miso() as u8) << 7
                    }
                    _ => plus1.unwrap_or(open_bus(addr)),
                }
            }
            Region::Jim => open_bus(addr),
        }
    }

    fn fetch(&mut self, region: Region, addr: u16) -> u8 {
        match region {
            Region::Ram => self.memory.ram[addr as usize],
            Region::Keyboard => self.keyboard.read(addr),
            Region::Os | Region::PagedRom(_) => {
                self.memory.read_rom(region, addr).unwrap_or(open_bus(addr))
            }
            Region::Sheila => {
                let os = self.memory.os_byte(addr);
                self.ula.read(addr, os)
            }
            Region::Fred => self.read_fred(addr),
            Region::Jim => open_bus(addr),
        }
    }

    /// Make `disc` (a disc number on the card) the title whose tape-style requests
    /// the shim answers: its `SEQ` file lists the files in tape order. Disc 0 (the
    /// menu) or a disc with no `SEQ` switches the shim off.
    ///
    /// A title kept as its tape (`SEQ` says `#tape`; see `menu::convert::tape_backed`) has
    /// its `TAPE` file (a UEF) put in the cassette deck instead, and no shim: it loads as
    /// from the tape. A tape the card put in the deck is taken out when another title is
    /// selected.
    pub fn select_title(&mut self, disc: u16, directory: char) {
        self.shim = None;
        if std::mem::take(&mut self.card_tape) {
            self.tape.eject();
        }
        let Some(mmc) = self.mmc.as_mut() else {
            return;
        };
        if disc == 0 {
            return;
        }
        let offset = super::mmb::disc_offset(disc as usize) as u64;
        let bytes = mmc.card.read_bytes(offset, super::mmb::DISC_BYTES);
        if let Ok(image) = super::disk::DiskImage::from_bytes(bytes, 1)
            && let Some(seq) = image.read_file_in(directory, "SEQ")
        {
            if seq.starts_with(b"#tape") {
                if let Some(uef) = image.read_file_in(directory, "TAPE")
                    && let Ok(tape) = super::tape::TapeImage::from_uef(&uef)
                {
                    self.tape.insert(tape);
                    self.card_tape = true;
                }
                return;
            }
            let mut shim = TapeShim::parse(&String::from_utf8_lossy(&seq));
            if !shim.is_empty() {
                let mut vectors = [0u8; 14];
                vectors.copy_from_slice(&self.memory.ram[0x212..0x220]);
                shim.vectors = Some(vectors);
                let mut table = [0u8; 16];
                table.copy_from_slice(&self.memory.ram[0x2A1..0x2B1]);
                shim.rom_table = Some(table);
                let mut ext = [0u8; super::tapeshim::EXT_VECTOR_BYTES];
                let bytes = ext.len();
                ext.copy_from_slice(&self.memory.ram[0xD9D..0xD9D + bytes]);
                shim.ext_vectors = Some(ext);
                let mut state = [0u8; super::tapeshim::PLUS1_STATE_BYTES];
                let at = super::tapeshim::PLUS1_STATE_AT;
                let n = state.len();
                state.copy_from_slice(&self.memory.ram[at..at + n]);
                shim.plus1_state = Some(state);
                let catalogue = image.catalogue();
                shim.attach_data(|name| {
                    let entry = catalogue
                        .iter()
                        .find(|f| f.directory == directory && f.name.eq_ignore_ascii_case(name))?;
                    Some((
                        image.read_file_in(directory, name)?,
                        entry.load_address as u16,
                        entry.exec_address as u16,
                    ))
                });
                shim.attach_high(|name| {
                    let entry = catalogue
                        .iter()
                        .find(|f| f.directory == directory && f.name.eq_ignore_ascii_case(name))?;
                    Some((entry.load_address, entry.exec_address))
                });
                self.shim = Some(shim);
            }
        }
    }

    /// A read from the 1 MHz bus: the Plus 1 or Plus 3 if they answer, else
    /// nothing does.
    fn read_fred(&mut self, addr: u16) -> u8 {
        // The card's MISO line is the printer port's Ack input, bit 7 of `&FC72`.
        if let (Some(mmc), 0xFC72) = (&self.mmc, addr) {
            let rest = self
                .plus1
                .as_mut()
                .and_then(|p| p.read(addr))
                .unwrap_or(open_bus(addr));
            return rest & 0x7F | (mmc.miso() as u8) << 7;
        }
        self.plus1
            .as_mut()
            .and_then(|p| p.read(addr))
            .or_else(|| self.plus3.as_mut().and_then(|p| p.read(addr)))
            .unwrap_or(open_bus(addr))
    }
}

/// The address the menu writes the high byte of the disc number to, before the low
/// byte (`&FC9F`) selects the title.
pub const SHIM_HIGH_PORT: u16 = 0xFC9D;

/// The address the menu writes the title's directory letter to, before the disc
/// number (a card's discs hold several titles, each in a directory of its own).
pub const SHIM_DIR_PORT: u16 = 0xFC9E;

/// The address the menu writes a disc number to (`?&FC9F=n`) to select a title
/// for the tape-on-disc shim. It is part of the emulation, not of an Electron.
pub const SHIM_PORT: u16 = 0xFC9F;

/// What a read from nowhere returns. The real bus floats; the high byte of
/// the address is what Elkulator returns, and what was last on the bus is
/// often the operand's high byte.
pub fn open_bus(addr: u16) -> u8 {
    (addr >> 8) as u8
}

impl Bus for ElectronBus {
    fn read(&mut self, addr: u16) -> u8 {
        let region = Region::of(addr, self.ula.rom_page);
        self.wait_for(region);
        if self.debug.watching() {
            self.debug.note_access(addr, false, None, self.ticks);
        }
        self.fetch(region, addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        let region = Region::of(addr, self.ula.rom_page);
        self.wait_for(region);
        if self.debug.watching() {
            self.debug.note_access(addr, true, Some(value), self.ticks);
        }
        match region {
            Region::Ram => self.memory.ram[addr as usize] = value,
            Region::Sheila => self.ula.write(addr, value),
            Region::Fred => {
                // The menu says which title's disc it has mounted.
                if addr == SHIM_DIR_PORT && self.mmc.is_some() {
                    self.shim_dir = value;
                    return;
                }
                if addr == SHIM_HIGH_PORT && self.mmc.is_some() {
                    self.shim_disc_high = value;
                    return;
                }
                if addr == SHIM_PORT && self.mmc.is_some() {
                    let disc = u16::from(self.shim_disc_high) << 8 | u16::from(value);
                    self.select_title(disc, self.shim_dir as char);
                    return;
                }
                // With a card the printer data port is the card's SPI bus.
                if let (Some(mmc), 0xFC71) = (&mut self.mmc, addr) {
                    mmc.write(value);
                } else if let Some(plus1) = &mut self.plus1 {
                    plus1.write(addr, value);
                }
                if let Some(plus3) = &mut self.plus3 {
                    plus3.write(addr, value);
                }
            }
            Region::PagedRom(_) => self.memory.write_rom(region, addr, value),
            _ => {} // ROM, keyboard and unused expansion space ignore writes
        }
    }

    fn irq_asserted(&mut self) -> bool {
        self.ula.irq() || self.external_irq
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::memory::ROM_SIZE;

    fn bus() -> ElectronBus {
        let mut bus = ElectronBus::new();
        let mut os = [0u8; ROM_SIZE];
        os[0] = 0xAA; // C000
        bus.memory.load_os(&os).unwrap();
        bus.memory.load_rom(10, &[0x55; ROM_SIZE]).unwrap();
        bus.ula.write(0xFE05, 0x0A);
        bus
    }

    #[test]
    fn ram_round_trip() {
        let mut b = bus();
        b.write(0x1234, 0x99);
        assert_eq!(b.read(0x1234), 0x99);
        assert_eq!(b.peek(0x1234), 0x99);
    }

    #[test]
    fn rom_reads_and_ignored_writes() {
        let mut b = bus();
        assert_eq!(b.read(0xC000), 0xAA);
        assert_eq!(b.read(0x8000), 0x55, "BASIC in slot 10");
        b.write(0xC000, 0x11);
        b.write(0x8000, 0x11);
        assert_eq!(b.read(0xC000), 0xAA);
        assert_eq!(b.read(0x8000), 0x55);
    }

    #[test]
    fn empty_rom_slot_reads_open_bus() {
        let mut b = bus();
        b.ula.write(0xFE05, 0x0C); // out of BASIC's protected slot first
        b.ula.write(0xFE05, 0x04); // slot 4, nothing fitted
        assert_eq!(b.read(0x9ABC), 0x9A);
    }

    #[test]
    fn keyboard_is_read_through_slot_8() {
        let mut b = bus();
        b.keyboard.set_key((12, 2), true); // A
        b.ula.write(0xFE05, 0x08);
        assert_eq!(b.read(0x8000), 0x04);
        assert_eq!(b.read(0xBFFF), 0);
        b.ula.write(0xFE05, 0x0A);
        assert_eq!(b.read(0x8000), 0x55, "BASIC again");
    }

    #[test]
    fn ula_registers_through_the_bus() {
        let mut b = bus();
        b.write(0xFE07, 0b0011_0010);
        assert_eq!(b.ula.mode.number(), 6);
        assert_eq!(b.read(0xFE00) & 0x80, 0x80);
        assert_eq!(b.read(0xFE02), 0xFE, "unreadable on an Issue 6 ULA");
    }

    #[test]
    fn unused_expansion_space_reads_open_bus() {
        let mut b = bus();
        assert_eq!(b.read(0xFC40), 0xFC);
        assert_eq!(b.read(0xFD10), 0xFD);
    }

    #[test]
    fn time_passes_as_the_ula_dictates() {
        let mut b = bus();
        // Mode 6 (40 columns): no screen contention. ROM = 1 tick.
        assert_eq!(b.ticks, 0);
        b.read(0xC000);
        assert_eq!(b.ticks, 1);
        b.read(0x1000); // RAM from an odd tick: 3
        assert_eq!(b.ticks, 4);
        b.read(0x1000); // RAM from an even tick: 2
        assert_eq!(b.ticks, 6);
        b.read(0xFE00); // I/O: 2
        assert_eq!(b.ticks, 8);
    }

    #[test]
    fn ram_waits_for_the_screen_in_an_80_column_mode() {
        let mut b = bus();
        b.write(0xFE07, 0); // mode 0
        let before = b.ticks;
        assert_eq!(b.raster_tick(), before as u32 % 128);
        // Run to the start of a line, then read RAM.
        while b.ula.raster.tick != 0 {
            b.read(0xC000);
        }
        let start = b.ticks;
        b.read(0x1000);
        assert_eq!(b.ticks - start, 82, "held until the display window ends");
    }

    #[test]
    fn the_beam_moves_with_time() {
        let mut b = bus();
        for _ in 0..200 {
            b.read(0xC000);
        }
        assert_eq!(b.ula.raster.tick + b.ula.raster.line * 128, 200);
    }

    #[test]
    fn irq_comes_from_the_ula_or_outside() {
        let mut b = bus();
        assert!(!b.irq_asserted());
        b.external_irq = true;
        assert!(b.irq_asserted());
        b.external_irq = false;
        b.ula.write(0xFE00, 0x08);
        b.ula.interrupts.raise(crate::machine::ula::interrupts::RTC);
        assert!(b.irq_asserted());
    }

    #[test]
    fn nmi_edge_is_seen_once() {
        let mut b = bus();
        assert!(!b.take_nmi_edge());
        b.nmi_edge = true;
        assert!(b.take_nmi_edge());
        assert!(!b.take_nmi_edge());
    }

    impl ElectronBus {
        fn raster_tick(&self) -> u32 {
            (self.ticks % 128) as u32
        }
    }
}
