//! The whole computer: a 6502 (the `m6502` crate) wired to an [`ElectronBus`].

use std::path::Path;

use m6502::{Cpu, Nmos};

use super::bus::ElectronBus;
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
        self.cpu.step(&mut self.bus)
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
