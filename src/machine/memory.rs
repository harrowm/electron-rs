//! The Electron's memory map: 32K of RAM, the OS ROM, and the paged ROM space.
//!
//! ```text
//! 0000-7FFF  RAM (shared with the ULA: it is the video memory too)
//! 8000-BFFF  the paged ROM slot, chosen by FE05 (16 slots, see [`RomPage`])
//! C000-FBFF  the OS ROM
//! FC00-FCFF  FRED: 1 MHz expansion bus (Plus 1, Plus 3, ...)
//! FD00-FDFF  JIM: 1 MHz expansion bus (paged memory cards)
//! FE00-FEFF  SHEILA: the ULA's registers
//! FF00-FFFF  the OS ROM
//! ```
//!
//! The paged ROM slots: 0 to 7 are sideways ROMs on expansion cartridges,
//! 8 and 9 are the keyboard (read through the address bus), 10 and 11 are the
//! BASIC ROM (one chip answering in two slots), and 12 to 15 are for
//! expansions (the Plus 1's ROM is in 12, the Plus 3's ADFS in 13 and 15 ...).

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::timing::AccessKind;

pub const RAM_SIZE: usize = 0x8000;
pub const ROM_SIZE: usize = 0x4000;
pub const ROM_SLOTS: usize = 16;

/// The ROM slot in use at 8000-BFFF, as `FE05` last set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomPage {
    /// `FE05` bit 3: slots 8 to 15 when set, slots 0 to 7 when clear.
    pub high: bool,
    /// `FE05` bits 0 to 2.
    pub low_bits: u8,
}

impl RomPage {
    pub fn number(self) -> u8 {
        (self.high as u8) << 3 | (self.low_bits & 7)
    }

    /// What `FE05` does with a written value. Slots 8 to 11 (the keyboard and
    /// BASIC) are special: while one of them is paged in, a write with bit 3
    /// clear is ignored, so that clearing an interrupt by writing a value
    /// with 0 in the low nibble cannot page BASIC out by accident.
    pub fn write(&mut self, value: u8) {
        let bank_8_to_11 = self.high && self.low_bits & 4 == 0;
        if bank_8_to_11 && value & 8 == 0 {
            return;
        }
        self.high = value & 8 != 0;
        self.low_bits = value & 7;
    }
}

/// What the CPU is talking to at an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Ram,
    /// The OS ROM.
    Os,
    /// A paged ROM slot (0 to 7 and 10 to 15: 8 and 9 are the keyboard).
    PagedRom(u8),
    /// The keyboard, read through the address lines (slots 8 and 9).
    Keyboard,
    Fred,
    Jim,
    Sheila,
}

impl Region {
    pub fn of(addr: u16, page: RomPage) -> Region {
        match addr {
            0x0000..=0x7FFF => Region::Ram,
            0x8000..=0xBFFF => match page.number() {
                8 | 9 => Region::Keyboard,
                // The BASIC ROM answers in both of its slots.
                10 | 11 => Region::PagedRom(10),
                n => Region::PagedRom(n),
            },
            0xFC00..=0xFCFF => Region::Fred,
            0xFD00..=0xFDFF => Region::Jim,
            0xFE00..=0xFEFF => Region::Sheila,
            _ => Region::Os,
        }
    }

    /// How the ULA times an access to it.
    pub fn access_kind(self) -> AccessKind {
        match self {
            Region::Ram => AccessKind::Ram,
            Region::Os | Region::PagedRom(_) => AccessKind::Rom,
            Region::Keyboard | Region::Fred | Region::Jim | Region::Sheila => AccessKind::Io,
        }
    }
}

#[derive(Debug)]
pub struct RomError(pub String);

impl std::fmt::Display for RomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RomError {}

pub struct Memory {
    pub ram: Box<[u8; RAM_SIZE]>,
    os: Box<[u8; ROM_SIZE]>,
    roms: [Option<Box<[u8; ROM_SIZE]>>; ROM_SLOTS],
    /// Per slot: the offset in the slot from which it is RAM, not ROM (a ROM
    /// that keeps its workspace in its own slot, as the DFS does). `ROM_SIZE`
    /// means none.
    workspace_from: [usize; ROM_SLOTS],
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

fn rom_from(bytes: &[u8], name: &str) -> Result<Box<[u8; ROM_SIZE]>, RomError> {
    let array: [u8; ROM_SIZE] = bytes
        .try_into()
        .map_err(|_| RomError(format!("{name} is {} bytes, not {ROM_SIZE}", bytes.len())))?;
    Ok(Box::new(array))
}

impl Memory {
    pub fn new() -> Self {
        Memory {
            ram: Box::new([0; RAM_SIZE]),
            os: Box::new([0xFF; ROM_SIZE]),
            roms: Default::default(),
            workspace_from: [ROM_SIZE; ROM_SLOTS],
        }
    }

    pub fn load_os(&mut self, bytes: &[u8]) -> Result<(), RomError> {
        self.os = rom_from(bytes, "OS ROM")?;
        Ok(())
    }

    /// Fit a 16K ROM in a paged slot. BASIC goes in slot 10.
    pub fn load_rom(&mut self, slot: u8, bytes: &[u8]) -> Result<(), RomError> {
        let slot = slot as usize;
        assert!(slot < ROM_SLOTS && slot != 8 && slot != 9, "not a ROM slot");
        self.roms[slot] = Some(rom_from(bytes, &format!("ROM {slot}"))?);
        Ok(())
    }

    /// Fit a ROM smaller than 16K (the Plus 1's is 4K): it repeats to fill the
    /// slot, as a smaller chip with unconnected address lines would.
    pub fn load_rom_repeated(&mut self, slot: u8, bytes: &[u8]) -> Result<(), RomError> {
        if bytes.is_empty() || !ROM_SIZE.is_multiple_of(bytes.len()) {
            return Err(RomError(format!(
                "ROM {slot} is {} bytes: not a size that divides 16K",
                bytes.len()
            )));
        }
        let repeated: Vec<u8> = bytes.iter().copied().cycle().take(ROM_SIZE).collect();
        self.load_rom(slot, &repeated)
    }

    /// Make the part of a slot from `offset` (from the start of the slot)
    /// writable. The DFS ROM's image stops short of the end of its 16K and
    /// it keeps its workspace in the rest of the slot, so that part must hold
    /// what is written to it. It starts out as it was loaded (zero).
    pub fn set_workspace_ram(&mut self, slot: u8, offset: usize) {
        assert!(offset <= ROM_SIZE);
        self.workspace_from[slot as usize] = offset;
    }

    /// The slot's workspace RAM (empty if it has none or no ROM).
    pub fn workspace_ram(&self, slot: u8) -> &[u8] {
        let from = self.workspace_from[slot as usize];
        self.roms[slot as usize]
            .as_ref()
            .map_or(&[][..], |rom| &rom[from..])
    }

    /// Put back workspace RAM saved earlier.
    pub fn restore_workspace_ram(&mut self, slot: u8, bytes: &[u8]) {
        let from = self.workspace_from[slot as usize];
        if let Some(rom) = self.roms[slot as usize].as_mut() {
            let n = bytes.len().min(ROM_SIZE - from);
            rom[from..from + n].copy_from_slice(&bytes[..n]);
        }
    }

    /// A write into a paged slot: it lands only in the slot's workspace RAM.
    pub fn write_rom(&mut self, region: Region, addr: u16, value: u8) {
        if let Region::PagedRom(n) = region {
            let offset = addr as usize & (ROM_SIZE - 1);
            if offset >= self.workspace_from[n as usize]
                && let Some(rom) = self.roms[n as usize].as_mut()
            {
                rom[offset] = value;
            }
        }
    }

    /// Take a ROM out of its slot.
    pub fn unload_rom(&mut self, slot: u8) {
        self.roms[slot as usize] = None;
        self.workspace_from[slot as usize] = ROM_SIZE;
    }

    /// Load the OS and BASIC from `dir` (`os100.rom`, `basic2.rom`).
    pub fn load_standard_roms(&mut self, dir: &Path) -> Result<(), RomError> {
        let read = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| RomError(format!("{name}: {e}")))
        };
        self.load_os(&read("os100.rom")?)?;
        self.load_rom(10, &read("basic2.rom")?)?;
        Ok(())
    }

    pub fn has_rom(&self, slot: u8) -> bool {
        self.roms[slot as usize].is_some()
    }

    /// Write bytes into the OS ROM image at `addr` (`&C000` to `&FBFF`). The
    /// tape-on-disc shim uses the padding at the end of the OS ROM, where nothing
    /// is, as a place to put a rewritten name that the program will read.
    pub fn write_os(&mut self, addr: u16, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            let at = (addr as usize + i) & (ROM_SIZE - 1);
            self.os[at] = b;
        }
    }

    pub fn os_byte(&self, addr: u16) -> u8 {
        self.os[addr as usize & (ROM_SIZE - 1)]
    }

    /// The byte a ROM region gives, or `None` if the slot is empty.
    pub fn read_rom(&self, region: Region, addr: u16) -> Option<u8> {
        match region {
            Region::Os => Some(self.os_byte(addr)),
            Region::PagedRom(n) => self.roms[n as usize]
                .as_ref()
                .map(|rom| rom[addr as usize & (ROM_SIZE - 1)]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(number: u8) -> RomPage {
        RomPage {
            high: number & 8 != 0,
            low_bits: number & 7,
        }
    }

    #[test]
    fn address_map() {
        let p = page(10);
        assert_eq!(Region::of(0x0000, p), Region::Ram);
        assert_eq!(Region::of(0x7FFF, p), Region::Ram);
        assert_eq!(Region::of(0x8000, p), Region::PagedRom(10));
        assert_eq!(Region::of(0xBFFF, p), Region::PagedRom(10));
        assert_eq!(Region::of(0xC000, p), Region::Os);
        assert_eq!(Region::of(0xFBFF, p), Region::Os);
        assert_eq!(Region::of(0xFC00, p), Region::Fred);
        assert_eq!(Region::of(0xFD80, p), Region::Jim);
        assert_eq!(Region::of(0xFE05, p), Region::Sheila);
        assert_eq!(Region::of(0xFF00, p), Region::Os);
        assert_eq!(Region::of(0xFFFF, p), Region::Os);
    }

    #[test]
    fn slots_8_and_9_are_the_keyboard_and_10_and_11_are_basic() {
        for n in [8, 9] {
            assert_eq!(Region::of(0x9000, page(n)), Region::Keyboard);
        }
        for n in [10, 11] {
            assert_eq!(Region::of(0x9000, page(n)), Region::PagedRom(10));
        }
        for n in [0, 1, 7, 12, 15] {
            assert_eq!(Region::of(0x9000, page(n)), Region::PagedRom(n));
        }
    }

    #[test]
    fn access_kinds() {
        assert_eq!(Region::Ram.access_kind(), AccessKind::Ram);
        assert_eq!(Region::Os.access_kind(), AccessKind::Rom);
        assert_eq!(Region::PagedRom(3).access_kind(), AccessKind::Rom);
        for io in [Region::Keyboard, Region::Fred, Region::Jim, Region::Sheila] {
            assert_eq!(io.access_kind(), AccessKind::Io);
        }
    }

    #[test]
    fn fe05_paging_rule() {
        let mut p = RomPage::default();
        p.write(0x03);
        assert_eq!(p.number(), 3, "slots 0-7: anything is honoured");
        p.write(0x0C);
        assert_eq!(p.number(), 12, "slots 12-15: anything is honoured");
        p.write(0x00);
        assert_eq!(p.number(), 0);
        p.write(0x0A);
        assert_eq!(p.number(), 10);
        p.write(0x30);
        assert_eq!(
            p.number(),
            10,
            "with BASIC paged in, bit 3 clear is ignored"
        );
        p.write(0x28);
        assert_eq!(
            p.number(),
            8,
            "bit 3 set is honoured (and the keyboard is 8)"
        );
        p.write(0x00);
        assert_eq!(p.number(), 8, "the keyboard slot is protected the same way");
        p.write(0x0D);
        assert_eq!(p.number(), 13);
    }

    #[test]
    fn rom_loading_checks_the_size() {
        let mut m = Memory::new();
        assert!(m.load_os(&[0; 100]).is_err());
        assert!(m.load_rom(10, &[0; ROM_SIZE]).is_ok());
        assert!(m.has_rom(10) && !m.has_rom(11));
        assert_eq!(m.read_rom(Region::PagedRom(10), 0x8123), Some(0));
        assert_eq!(m.read_rom(Region::PagedRom(4), 0x8123), None);
        assert_eq!(m.read_rom(Region::Ram, 0), None);
    }

    #[test]
    fn rom_addresses_wrap_into_the_16k_image() {
        let mut m = Memory::new();
        let mut os = [0u8; ROM_SIZE];
        os[0] = 0x11;
        os[ROM_SIZE - 1] = 0x22;
        m.load_os(&os).unwrap();
        assert_eq!(m.os_byte(0xC000), 0x11);
        assert_eq!(m.os_byte(0xFFFF), 0x22);
    }

    #[test]
    fn a_slots_workspace_is_ram_and_the_rest_stays_rom() {
        let mut m = Memory::new();
        m.load_rom(3, &[0x11; ROM_SIZE]).unwrap();
        let region = Region::PagedRom(3);
        m.write_rom(region, 0x9000, 0x22);
        assert_eq!(m.read_rom(region, 0x9000), Some(0x11), "no workspace yet");
        m.set_workspace_ram(3, 0x2C00);
        m.write_rom(region, 0xAB00, 0x33);
        assert_eq!(m.read_rom(region, 0xAB00), Some(0x11), "below it: ROM");
        m.write_rom(region, 0xAC00, 0x44);
        m.write_rom(region, 0xBFFF, 0x55);
        assert_eq!(m.read_rom(region, 0xAC00), Some(0x44));
        assert_eq!(m.read_rom(region, 0xBFFF), Some(0x55));
        let saved = m.workspace_ram(3).to_vec();
        assert_eq!(saved.len(), 0x1400);
        m.write_rom(region, 0xAC00, 0);
        m.restore_workspace_ram(3, &saved);
        assert_eq!(m.read_rom(region, 0xAC00), Some(0x44));
        m.write_rom(Region::Os, 0xC000, 1); // not a slot: ignored
        m.unload_rom(3);
        assert!(m.workspace_ram(3).is_empty());
        m.restore_workspace_ram(3, &saved); // no ROM: nothing to do
    }

    #[test]
    fn small_roms_repeat_to_fill_the_slot_and_can_be_removed() {
        let mut m = Memory::new();
        m.load_rom_repeated(12, &[1, 2, 3, 4].repeat(1024)).unwrap(); // 4K
        assert_eq!(m.read_rom(Region::PagedRom(12), 0x8000), Some(1));
        assert_eq!(m.read_rom(Region::PagedRom(12), 0x8003), Some(4));
        assert_eq!(
            m.read_rom(Region::PagedRom(12), 0x9000),
            Some(1),
            "repeated"
        );
        assert!(m.load_rom_repeated(12, &[0; 3000]).is_err());
        assert!(m.load_rom_repeated(12, &[]).is_err());
        m.unload_rom(12);
        assert!(!m.has_rom(12));
    }

    #[test]
    fn missing_rom_file_is_an_error_naming_it() {
        let mut m = Memory::new();
        let e = m.load_standard_roms(Path::new("no/such/dir")).unwrap_err();
        assert!(e.to_string().contains("os100.rom"));
    }
}
