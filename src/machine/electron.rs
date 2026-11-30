//! The whole computer: a 6502 (the `m6502` crate) wired to an [`ElectronBus`].

use std::path::Path;

use m6502::{Cpu, Nmos};

use super::bus::ElectronBus;
use super::debug::{HistoryEntry, StopReason};
use super::disk::DiskImage;
use super::expansion::{
    ADFS_LOW_ROM_SLOT, ADFS_ROM_SLOT, DFS_ROM_SLOT, PLUS1_ROM_SLOT, Plus1, Plus3,
};
use super::memory::RomError;
use super::sdcard::{Mmc, SdCard};
use super::ula::Ula;

/// Ticks in 20 ms, the length of a frame (two fields add up to 80,000).
pub const TICKS_PER_FRAME: u64 = 40_000;

/// Which disc filing system ROMs the Plus 3 carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscRoms {
    pub adfs: bool,
    pub dfs: bool,
    /// Put ADFS in a slot below the DFS, so that the machine starts as a DFS
    /// machine (the highest slot wins); `*ADFS` and `*DFS` switch either way.
    pub dfs_first: bool,
}

impl Default for DiscRoms {
    /// ADFS and DFS both (ADFS takes priority).
    fn default() -> Self {
        DiscRoms {
            adfs: true,
            dfs: true,
            dfs_first: false,
        }
    }
}

/// The slot MMFS lives in (it is RAM: the sideways-RAM build keeps its
/// workspace in its own slot).
pub const MMFS_ROM_SLOT: u8 = 14;
/// The MMFS ROM's file name in the ROM folder.
pub const MMFS_ROM_FILE: &str = "eswmmfs.rom";

/// The CPU clock when nothing holds it: 2 MHz.
pub const CLOCK_HZ: f64 = 2_000_000.0;

pub struct Electron {
    pub cpu: Cpu<Nmos>,
    pub bus: ElectronBus,
}

impl Default for Electron {
    fn default() -> Self {
        Self::new()
    }
}

/// The DFS ROM's code ends at `$ABFF`; from `$AC00` its slot is workspace RAM
/// (its image is zero there, and it reads and writes `$B500-$BFFF`).
const DFS_WORKSPACE_OFFSET: usize = 0x2C00;

impl Electron {
    /// An Electron with no ROMs fitted.
    pub fn new() -> Self {
        Electron {
            cpu: Cpu::new(),
            bus: ElectronBus::new(),
        }
    }

    /// Fit the OS and BASIC from a folder, then switch on.
    pub fn load_roms(&mut self, dir: &Path) -> Result<(), RomError> {
        self.bus.memory.load_standard_roms(dir)?;
        self.power_on();
        Ok(())
    }

    /// Fit the Plus 1 (its ROM comes from `plus1.rom` in `dir`).
    pub fn fit_plus1(&mut self, dir: &Path) -> Result<(), RomError> {
        let rom = std::fs::read(dir.join("plus1.rom"))
            .map_err(|e| RomError(format!("plus1.rom: {e}")))?;
        self.bus.memory.load_rom_repeated(PLUS1_ROM_SLOT, &rom)?;
        self.bus.plus1.get_or_insert_with(Plus1::new);
        Ok(())
    }

    pub fn remove_plus1(&mut self) {
        self.bus.memory.unload_rom(PLUS1_ROM_SLOT);
        self.bus.plus1 = None;
    }

    /// Fit the Plus 3 with the disc filing systems chosen (ADFS from `adfs.rom`,
    /// DFS from `dfs.rom`, both in `dir`). With both fitted ADFS has priority
    /// (it is in the higher ROM slot) and starts up as the default; with only
    /// DFS the machine starts as a DFS machine.
    pub fn fit_plus3(&mut self, dir: &Path, roms: DiscRoms) -> Result<(), RomError> {
        let read = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| RomError(format!("{name}: {e}")))
        };
        self.bus.memory.unload_rom(ADFS_ROM_SLOT);
        self.bus.memory.unload_rom(ADFS_LOW_ROM_SLOT);
        if roms.adfs {
            let slot = if roms.dfs_first {
                ADFS_LOW_ROM_SLOT
            } else {
                ADFS_ROM_SLOT
            };
            self.bus.memory.load_rom(slot, &read("adfs.rom")?)?;
        }
        match roms.dfs {
            true => {
                self.bus.memory.load_rom(DFS_ROM_SLOT, &read("dfs.rom")?)?;
                self.bus
                    .memory
                    .set_workspace_ram(DFS_ROM_SLOT, DFS_WORKSPACE_OFFSET);
            }
            false => self.bus.memory.unload_rom(DFS_ROM_SLOT),
        }
        self.bus.plus3.get_or_insert_with(Plus3::new);
        Ok(())
    }

    /// Fit an SD card on the Plus 1's printer port, with the MMFS ROM (the
    /// sideways-RAM build, `eswmmfs.rom` in `dir`, which `scripts/fetch_mmfs.sh`
    /// downloads) in a RAM slot, so `PAGE` stays at `&E00`. Fits the Plus 1 too
    /// if it is not already there. The machine should be restarted afterwards.
    pub fn fit_card(&mut self, dir: &Path, card: SdCard) -> Result<(), RomError> {
        let rom = std::fs::read(dir.join(MMFS_ROM_FILE)).map_err(|e| {
            RomError(format!(
                "{MMFS_ROM_FILE}: {e} (run scripts/fetch_mmfs.sh to download it)"
            ))
        })?;
        if self.bus.plus1.is_none() {
            self.fit_plus1(dir)?;
        }
        self.bus.memory.load_rom(MMFS_ROM_SLOT, &rom)?;
        self.bus.memory.set_workspace_ram(MMFS_ROM_SLOT, 0);
        self.bus.mmc = Some(Mmc::new(card));
        Ok(())
    }

    pub fn remove_card(&mut self) {
        self.bus.memory.unload_rom(MMFS_ROM_SLOT);
        self.bus.mmc = None;
    }

    pub fn remove_plus3(&mut self) {
        self.bus.memory.unload_rom(ADFS_ROM_SLOT);
        self.bus.memory.unload_rom(ADFS_LOW_ROM_SLOT);
        self.bus.memory.unload_rom(DFS_ROM_SLOT);
        self.bus.plus3 = None;
    }

    /// Is a ROM fitted in a paged slot? (For tests and the status display.)
    pub fn memory_has_rom_for_tests(&self, slot: u8) -> bool {
        self.bus.memory.has_rom(slot)
    }

    /// Put a disk in a drive (0 or 1) of the Plus 3.
    pub fn insert_disk(&mut self, drive: usize, image: DiskImage) -> Result<(), String> {
        let plus3 = self.bus.plus3.as_mut().ok_or("the Plus 3 is not fitted")?;
        *plus3
            .drives
            .get_mut(drive)
            .ok_or("a Plus 3 has drives 0 and 1")? = Some(image);
        Ok(())
    }

    pub fn eject_disk(&mut self, drive: usize) -> Option<DiskImage> {
        self.bus.plus3.as_mut()?.drives.get_mut(drive)?.take()
    }

    /// Switch on: the RAM is cleared, the ULA starts fresh, and the CPU
    /// starts from the reset vector.
    pub fn power_on(&mut self) {
        self.bus.memory.ram.fill(0);
        self.bus.ula = Ula::power_on();
        self.bus.keyboard.release_all();
        self.bus.ticks = 0;
        self.bus.external_irq = false;
        self.bus.nmi_edge = false;
        self.bus.shim = None;
        if let Some(plus1) = &mut self.bus.plus1 {
            *plus1 = Plus1::new();
        }
        if let Some(plus3) = &mut self.bus.plus3 {
            plus3.reset();
        }
        self.cpu = Cpu::new();
        self.cpu.reset(&mut self.bus);
    }

    /// The BREAK key: reset the CPU and the ULA's registers; RAM is kept.
    pub fn reset(&mut self) {
        self.bus.ula.reset();
        if let Some(plus3) = &mut self.bus.plus3 {
            plus3.reset();
        }
        self.bus.external_irq = false;
        self.bus.nmi_edge = false;
        self.bus.shim = None;
        self.cpu.reset(&mut self.bus);
    }

    /// Run one instruction (or interrupt entry), returning the CPU cycles it
    /// took. The time it took is in `bus.ticks`.
    /// If a title's tape-on-disc shim is on and the CPU is about to enter `OSFILE`,
    /// `OSFIND` or `OSCLI`, answer the request as a tape would (see
    /// [`super::tapeshim`]): rewrite the name or command the program passed.
    pub fn shim_hook(&mut self) {
        const OSFILE: u16 = 0xFFDD;
        const OSFIND: u16 = 0xFFCE;
        const OSCLI: u16 = 0xFFF7;
        // The other filing-system calls: OSGBPB, OSBPUT, OSBGET, OSARGS.
        const OTHERS: [u16; 4] = [0xFFD1, 0xFFD4, 0xFFD7, 0xFFDA];
        /// Padding at the end of the OS ROM, where the rewritten text is put.
        const SCRATCH: u16 = 0xFB80;
        let pc = self.cpu.regs.pc;
        if !(matches!(pc, OSFILE | OSFIND | OSCLI) || OTHERS.contains(&pc))
            || self.bus.shim.is_none()
        {
            return;
        }
        // Keep the disc filing system in charge: put its vectors back if the
        // program has put the tape's in (as `*TAPE` would).
        if let Some(vectors) = self.bus.shim.as_ref().and_then(|s| s.vectors) {
            self.bus.memory.ram[0x212..0x220].copy_from_slice(&vectors);
        }
        let a = self.cpu.regs.a;
        let pointer = u16::from_le_bytes([self.cpu.regs.x, self.cpu.regs.y]);
        let text_at = |bus: &super::bus::ElectronBus, at: u16| -> String {
            (0..120u16)
                .map(|i| bus.peek(at.wrapping_add(i)))
                .take_while(|&b| b != 0x0D && b != 0)
                .map(|b| b as char)
                .collect()
        };
        // What to replace the name or command with, and where the pointer to it is.
        let (replacement, block) = match pc {
            OSFILE if a == 0xFF => {
                // A load: the parameter block's first word points at the name.
                let name_at = u16::from_le_bytes([
                    self.bus.peek(pointer),
                    self.bus.peek(pointer.wrapping_add(1)),
                ]);
                let name = text_at(&self.bus, name_at);
                (
                    self.bus.shim.as_mut().and_then(|s| s.file_name(&name)),
                    Some(pointer),
                )
            }
            OSFIND if a != 0 => {
                let name = text_at(&self.bus, pointer);
                (
                    self.bus.shim.as_mut().and_then(|s| s.file_name(&name)),
                    None,
                )
            }
            OSCLI => {
                let command = text_at(&self.bus, pointer);
                (
                    self.bus.shim.as_mut().and_then(|s| s.command(&command)),
                    None,
                )
            }
            _ => return,
        };
        let Some(text) = replacement else {
            return;
        };
        // The tape filing system sets the break/escape effects (OSBYTE &C8, kept at
        // &258) to 3 while it loads, and some loaders check for that (they read the
        // old value back with OSBYTE &C8 and crash if it is not 3: a test that the
        // program came from a tape). A request answered as a tape's is the same.
        self.bus.memory.ram[0x258] = 3;
        let mut bytes = text.into_bytes();
        bytes.push(0x0D);
        self.bus.memory.write_os(SCRATCH, &bytes);
        match block {
            Some(block) if (block as usize) + 1 < self.bus.memory.ram.len() => {
                self.bus.memory.ram[block as usize] = SCRATCH as u8;
                self.bus.memory.ram[block as usize + 1] = (SCRATCH >> 8) as u8;
            }
            Some(_) => {}
            None => {
                self.cpu.regs.x = SCRATCH as u8;
                self.cpu.regs.y = (SCRATCH >> 8) as u8;
            }
        }
    }

    pub fn step(&mut self) -> u64 {
        // The debugger's history and "step out" need to see each step; when
        // neither is on this costs two flag checks.
        let (recording, step_out) = (self.bus.debug.recording, self.bus.debug.step_out.is_some());
        let pc = self.cpu.regs.pc;
        let mut bytes = [0; 3];
        if recording || step_out {
            for (offset, byte) in bytes.iter_mut().enumerate() {
                *byte = self.bus.peek(pc.wrapping_add(offset as u16));
            }
        }
        if recording {
            let entry = HistoryEntry {
                cycle: self.bus.ticks,
                regs: self.cpu.regs.clone(),
                bytes,
                interrupt: false,
            };
            self.bus.debug.record(entry);
        }
        if self.bus.shim.is_some() {
            self.shim_hook();
        }
        let cycles = self.cpu.step(&mut self.bus);
        let interrupted = self.cpu.took_interrupt();
        if recording && interrupted {
            self.bus.debug.mark_last_as_interrupt();
        }
        if step_out {
            let pc_now = self.cpu.regs.pc;
            self.bus
                .debug
                .note_step_for_step_out(bytes[0], interrupted, pc_now);
        }
        cycles
    }

    /// Run until at least `ticks` ticks have elapsed, or until a breakpoint
    /// or watchpoint stops us (the reason is returned).
    pub fn run_ticks(&mut self, ticks: u64) -> Option<StopReason> {
        let end = self.bus.ticks + ticks;
        while self.bus.ticks < end {
            let pc = self.cpu.regs.pc;
            // A breakpoint's condition is looked at only if there is one here.
            let condition_holds = self
                .bus
                .debug
                .conditions
                .get(&pc)
                .is_none_or(|condition| condition.holds(&self.cpu.regs, |a| self.bus.peek(a)));
            if let Some(reason) = self.bus.debug.check_before_instruction(pc, condition_holds) {
                return Some(reason);
            }
            self.step();
            if let Some(reason) = self.bus.debug.stop.take() {
                return Some(reason);
            }
        }
        None
    }

    /// For "step over": if the next instruction is a `JSR`, the address just
    /// after it (where the subroutine will return to).
    pub fn step_over_target(&self) -> Option<u16> {
        const JSR: u8 = 0x20;
        let pc = self.cpu.regs.pc;
        (self.bus.peek(pc) == JSR).then_some(pc.wrapping_add(3))
    }

    /// Run until the machine clock reaches `ticks` (instructions are not cut
    /// short, so it can end a few ticks over).
    pub fn run_until(&mut self, ticks: u64) {
        while self.bus.ticks < ticks {
            if self.bus.shim.is_some() {
                self.shim_hook();
            }
            self.cpu.step(&mut self.bus);
        }
    }

    /// Run for 20 ms of emulated time.
    pub fn run_frame(&mut self) {
        self.run_until(self.bus.ticks + TICKS_PER_FRAME);
    }
}
