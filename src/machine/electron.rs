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
        // Waiting out the time a tape would take (see `TapeShim::stall`): the CPU
        // spins on a `JMP` to itself, so interrupts run as usual, until it is over.
        if let Some(stall) = self.bus.shim.as_ref().and_then(|s| s.stall) {
            if self.bus.ticks >= stall.until {
                self.cpu.regs.pc = stall.resume;
                if let Some(shim) = self.bus.shim.as_mut() {
                    shim.stall = None;
                }
            }
            return;
        }
        // A tape machine has no disc ROM selected while a program runs: the language ROM
        // (BASIC) stays paged in, and a program may call into it (a protection scheme
        // does). MMFS's `*RUN` jumps to the program with MMFS's own slot still selected.
        // When a program is running from RAM, page the language ROM back in.
        if pc < 0x8000 && self.bus.shim.as_ref().is_some_and(|s| s.irq.is_none()) {
            let language = self.bus.memory.ram[0x28C];
            if language < 16 && self.bus.ula.rom_page.number() != language {
                self.bus.ula.rom_page.write(language);
                self.bus.memory.ram[0xF4] = language;
            }
        }
        // An interrupt taken in the middle of a sideways ROM's code: the OS clears the
        // interrupt with a write to `FE05` that pages ROM 0 in unless the keyboard scan
        // that follows pages the ROM back (a game that turns the keyboard off with
        // `OSBYTE &B2` never gets it), and the `RTI` then lands in the wrong ROM. Put the
        // ROM that was paged in when the interrupt came back at that `RTI`.
        if let Some((_, rom, at)) = self.bus.shim.as_ref().and_then(|s| s.irq)
            && (self.bus.peek(pc) == 0x40 || self.bus.ticks > at + 100_000)
        {
            if self.bus.peek(pc) == 0x40 {
                if self.bus.ula.rom_page.number() != rom {
                    self.bus.ula.rom_page.write(rom);
                }
                // (and the OS's copy of the ROM number, which the paging below may have set)
                self.bus.memory.ram[0xF4] = rom;
            }
            if let Some(shim) = self.bus.shim.as_mut() {
                shim.irq = None;
            }
        }
        // The Plus 1 ROM's variables (`&D68` to `&D6F`) lie in a page a tape program may
        // fill with data. While the Plus 1 ROM answers a service call, give it its own
        // state; when it returns, keep that and give the program its own bytes again.
        if let Some(shim) = self.bus.shim.as_mut() {
            use super::tapeshim::{PLUS1_STATE_AT as AT, PLUS1_STATE_BYTES as N};
            let sp = self.cpu.regs.sp;
            let ram = &mut self.bus.memory.ram;
            if let Some((entry, own)) = shim.plus1_swap {
                if sp > entry {
                    let mut theirs = [0u8; N];
                    theirs.copy_from_slice(&ram[AT..AT + N]);
                    shim.plus1_state = Some(theirs);
                    ram[AT..AT + N].copy_from_slice(&own);
                    shim.plus1_swap = None;
                }
            } else if pc == 0x8003
                && self.bus.ula.rom_page.number() == 12
                && let Some(state) = shim.plus1_state
            {
                let mut own = [0u8; N];
                own.copy_from_slice(&ram[AT..AT + N]);
                ram[AT..AT + N].copy_from_slice(&state);
                shim.plus1_swap = Some((sp, own));
            }
        }
        // The OS's extended-vector dispatcher (`&FF51`) looks up the ROM and address behind
        // a filing-system vector in a table in main RAM at `&D9D`, which a tape program
        // may have loaded over. At the lookup (`&FF67`, after the frame is built) do it
        // from the copy taken when the title was chosen: the same four stores and the
        // load the OS code makes, then go on at the ROM-select call (`&FF7E`).
        if pc == 0xFF67
            && let Some(table) = self.bus.shim.as_ref().and_then(|s| s.ext_vectors)
        {
            let sp = self.cpu.regs.x as usize;
            let ram = &mut self.bus.memory.ram;
            let y = ram[0x10A + sp] as usize;
            if y + 2 < table.len() {
                ram[0x105 + sp] = table[y];
                ram[0x106 + sp] = table[y + 1];
                ram[0x109 + sp] = ram[0xF4];
                self.cpu.regs.a = table[y + 2];
                self.cpu.regs.y = y as u8;
                self.cpu.regs.pc = 0xFF7E;
                return;
            }
        }
        // `OSBYTE &8B` is `*OPT`: options 2 and 3 are the tape's (error handling, the gap
        // between blocks) and MMFS refuses them with "Bad option". (Option 0, messages,
        // is the card's too: Quest for Freedom needs it to get through.)
        // A title with its tape shim on means nothing by them on a disc: do nothing.
        if pc == 0xFFF4
            && self.cpu.regs.a == 0x8B
            && matches!(self.cpu.regs.x, 2 | 3)
            && self.bus.shim.is_some()
        {
            self.cpu.regs.pc = 0xE39E; // an RTS in the OS ROM
            return;
        }
        // Watford DFS's `*MRUN` and `*MLOAD` (load high, then move down, so that a
        // program can load over the disc filing system's workspace): the card's MMFS
        // keeps its workspace in its own sideways RAM, so a plain `*RUN` or `*LOAD`
        // does the same job. Disc images made for the Watford DFS use them.
        if pc == OSCLI && self.bus.mmc.is_some() {
            let pointer = u16::from_le_bytes([self.cpu.regs.x, self.cpu.regs.y]);
            let text: String = (0..120u16)
                .map(|i| self.bus.peek(pointer.wrapping_add(i)))
                .take_while(|&b| b != 0x0D && b != 0)
                .map(|b| b as char)
                .collect();
            if let Some(new) = watford_to_plain(&text) {
                let mut bytes = new.into_bytes();
                bytes.push(0x0D);
                self.bus.memory.write_os(SCRATCH, &bytes);
                self.cpu.regs.x = SCRATCH as u8;
                self.cpu.regs.y = (SCRATCH >> 8) as u8;
            }
        }
        // A program that calls the filing-system vector (FSCV, `&21E`) itself to run a
        // file (`A=4`, X and Y pointing at the name) skips `OSCLI`; the name is
        // answered the same way, so it is treated as an `OSFIND` of that name.
        let fscv = u16::from_le_bytes([self.bus.memory.ram[0x21E], self.bus.memory.ram[0x21F]]);
        let fsc_run = pc == fscv && pc >= 0x8000 && self.cpu.regs.a == 4;
        if !(matches!(pc, OSFILE | OSFIND | OSCLI) || fsc_run || OTHERS.contains(&pc))
            || self.bus.shim.is_none()
        {
            return;
        }
        // Keep the disc filing system in charge: if a program has put the tape's
        // vectors back (a routine in the OS ROM, as `*TAPE` would), put the disc's
        // back. A vector that points into RAM is the program's own wrapper (a
        // loader that decrypts what it loads, say) and is left alone.
        if let Some(vectors) = self.bus.shim.as_ref().and_then(|s| s.vectors) {
            for (i, pair) in vectors.chunks(2).enumerate() {
                let at = 0x212 + 2 * i;
                let now = [self.bus.memory.ram[at], self.bus.memory.ram[at + 1]];
                let into_rom = now[1] >= 0xC0;
                if into_rom && now != [pair[0], pair[1]] {
                    self.bus.memory.ram[at] = pair[0];
                    self.bus.memory.ram[at + 1] = pair[1];
                }
            }
        }
        if let Some(table) = self.bus.shim.as_ref().and_then(|s| s.rom_table) {
            self.bus.memory.ram[0x2A1..0x2B1].copy_from_slice(&table);
        }
        const STALL_AT: u16 = 0xFBF0;
        let mut stall_started = false;
        let mut run_at: Option<u16> = None;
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
            _ if fsc_run => {
                let name = text_at(&self.bus, pointer);
                (
                    self.bus.shim.as_mut().and_then(|s| s.file_name(&name)),
                    None,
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
                // A load into the stack page is done here (see `TapeShim::low_load`)
                // and the command made to do nothing.
                let done = self.bus.shim.as_mut().and_then(|s| {
                    s.low_load(&command)
                        .map(|(addr, bytes)| (addr, bytes, None))
                        .or_else(|| s.hle_command(&command))
                });
                if let Some((addr, bytes, run)) = done {
                    for (i, b) in bytes.iter().enumerate() {
                        if let Some(cell) = self.bus.memory.ram.get_mut(addr as usize + i) {
                            *cell = *b;
                        }
                    }
                    run_at = run;
                    (Some(String::new()), None)
                } else {
                    (
                        self.bus.shim.as_mut().and_then(|s| s.command(&command)),
                        None,
                    )
                }
            }
            _ => return,
        };
        // A program may read back the spare bytes of the tape header's last block, kept by
        // the OS at `&3CB`, as a mark that it came from its own tape.
        if let Some(spare) = self.bus.shim.as_ref().and_then(|s| s.last_spare()) {
            self.bus.memory.ram[0x3CB..0x3CF].copy_from_slice(&spare);
        }
        // The tape OS keeps the header of the block it read last at `&3BE`: load address
        // (4 bytes), then execution address (4). A loader may jump through it:
        // `JMP (&3C2)` starts the program it has just loaded (Hobgoblin).
        if let Some((load, exec)) = self.bus.shim.as_ref().and_then(|s| s.last_addresses()) {
            let ram = &mut self.bus.memory.ram;
            ram[0x3BE..0x3C2].copy_from_slice(&[load as u8, (load >> 8) as u8, 0, 0]);
            ram[0x3C2..0x3C6].copy_from_slice(&[exec as u8, (exec >> 8) as u8, 0, 0]);
        }
        // The tape OS leaves the name of the file it read at `&3B2`, ended with a zero. A
        // program can jump through it (Astroplumber's `JMP (&3B7)` lands on the two
        // spaces its tape name ends with, which is where its code is).
        if let Some(name) = self.bus.shim.as_ref().and_then(|s| s.last_tape_name()) {
            let name: Vec<u8> = name.bytes().take(10).collect();
            let ram = &mut self.bus.memory.ram;
            ram[0x3B2..0x3B2 + name.len()].copy_from_slice(&name);
            ram[0x3B2 + name.len()] = 0;
        }
        // A file load while the program has an event handler in RAM (an interval
        // timer, say) takes as long as the tape would have, in machine time.
        if let Some(len) = self.bus.shim.as_mut().and_then(|s| s.take_file_len())
            && self.bus.memory.ram[0x221] < 0x80
            && matches!(pc, OSFILE | OSCLI)
            && let Some(shim) = self.bus.shim.as_mut()
        {
            shim.stall = Some(super::tapeshim::Stall {
                resume: pc,
                until: self.bus.ticks + super::tapeshim::TapeShim::tape_ticks(len),
            });
            self.bus
                .memory
                .write_os(STALL_AT, &[0x4C, STALL_AT as u8, (STALL_AT >> 8) as u8]);
            stall_started = true;
        }
        let Some(text) = replacement else {
            if stall_started {
                self.cpu.regs.pc = STALL_AT;
            }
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
        if stall_started {
            self.cpu.regs.pc = STALL_AT;
        } else if let Some(exec) = run_at {
            // A run the shim did itself: go straight to the program (it returns
            // to whoever called OSCLI, as the command would have).
            self.cpu.regs.pc = exec;
        }
    }

    /// Is the shim holding the CPU for the time a tape would have taken? (The
    /// window runs flat out meanwhile, as it does for a real tape.)
    pub fn shim_stalling(&self) -> bool {
        self.bus.shim.as_ref().is_some_and(|s| s.stall.is_some())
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
        if self.bus.shim.is_some() || self.bus.mmc.is_some() {
            self.shim_hook();
        }
        let cycles = self.cpu.step(&mut self.bus);
        let interrupted = self.cpu.took_interrupt();
        self.note_interrupt(interrupted);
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
            if self.bus.shim.is_some() || self.bus.mmc.is_some() {
                self.shim_hook();
            }
            self.cpu.step(&mut self.bus);
            let interrupted = self.cpu.took_interrupt();
            self.note_interrupt(interrupted);
        }
    }

    /// With a tape shim on: remember the stack pointer, ROM and time of an interrupt just
    /// taken (see the `RTI` handling in the shim hook).
    pub fn note_interrupt(&mut self, interrupted: bool) {
        if !interrupted {
            return;
        }
        let (sp, rom, at) = (
            self.cpu.regs.sp,
            self.bus.ula.rom_page.number(),
            self.bus.ticks,
        );
        if let Some(shim) = self.bus.shim.as_mut().filter(|s| s.irq.is_none()) {
            shim.irq = Some((sp, rom, at));
        }
    }

    /// Run for 20 ms of emulated time.
    pub fn run_frame(&mut self) {
        self.run_until(self.bus.ticks + TICKS_PER_FRAME);
    }
}

/// `*MRUN name` or `*MLOAD name addr` (and their abbreviations `MR.`, `ML.`) as the
/// `*RUN` or `*LOAD` that does the same on the card; `None` for any other command.
fn watford_to_plain(command: &str) -> Option<String> {
    let text = command.trim_start_matches(['*', ' ']);
    let letters = text.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let (word, after) = text.split_at(letters);
    let upper = word.to_ascii_uppercase();
    let dotted = after.starts_with('.');
    let verb = if upper == "MRUN" || (upper == "MR" && dotted) {
        "RUN"
    } else if upper == "MLOAD" || (upper == "ML" && dotted) {
        "LOAD"
    } else {
        return None;
    };
    let rest = after.strip_prefix('.').unwrap_or(after).trim_start();
    Some(format!("{verb} {rest}"))
}

#[cfg(test)]
mod watford_tests {
    use super::watford_to_plain;

    #[test]
    fn mrun_and_mload_become_run_and_load() {
        assert_eq!(watford_to_plain("MRUN SHAFT").as_deref(), Some("RUN SHAFT"));
        assert_eq!(
            watford_to_plain("*MR.  JACKS ").as_deref(),
            Some("RUN JACKS ")
        );
        assert_eq!(
            watford_to_plain("mload FILE 3000").as_deref(),
            Some("LOAD FILE 3000")
        );
        assert_eq!(watford_to_plain("ML.X").as_deref(), Some("LOAD X"));
        assert_eq!(watford_to_plain("RUN X"), None);
        assert_eq!(watford_to_plain("MR X"), None, "MR needs its dot");
        assert_eq!(watford_to_plain("MODE 1"), None);
    }
}
