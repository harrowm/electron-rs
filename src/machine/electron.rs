//! The whole computer: a 6502 (the `m6502` crate) wired to an [`ElectronBus`].

use std::path::Path;

use m6502::{Cpu, Nmos};

use super::bus::ElectronBus;
use super::debug::{HistoryEntry, StopReason};
use super::memory::RomError;
use super::ula::Ula;

/// Ticks in 20 ms, the length of a frame (two fields add up to 80,000).
pub const TICKS_PER_FRAME: u64 = 40_000;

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

    /// Switch on: the RAM is cleared, the ULA starts fresh, and the CPU
    /// starts from the reset vector.
    pub fn power_on(&mut self) {
        self.bus.memory.ram.fill(0);
        self.bus.ula = Ula::power_on();
        self.bus.keyboard.release_all();
        self.bus.ticks = 0;
        self.bus.external_irq = false;
        self.bus.nmi_edge = false;
        self.cpu = Cpu::new();
        self.cpu.reset(&mut self.bus);
    }

    /// The BREAK key: reset the CPU and the ULA's registers; RAM is kept.
    pub fn reset(&mut self) {
        self.bus.ula.reset();
        self.bus.external_irq = false;
        self.bus.nmi_edge = false;
        self.cpu.reset(&mut self.bus);
    }

    /// Run one instruction (or interrupt entry), returning the CPU cycles it
    /// took. The time it took is in `bus.ticks`.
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
            self.cpu.step(&mut self.bus);
        }
    }

    /// Run for 20 ms of emulated time.
    pub fn run_frame(&mut self) {
        self.run_until(self.bus.ticks + TICKS_PER_FRAME);
    }
}
