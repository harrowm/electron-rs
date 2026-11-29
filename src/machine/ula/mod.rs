//! The Electron's ULA: one chip that does video, sound, tape, keyboard scan,
//! ROM paging and interrupts, and holds the CPU's clock to share RAM.
//!
//! This module holds its registers (`FE00-FE0F`) and clock: the raster and
//! interrupts are in [`video`] and [`interrupts`]. The picture, sound and
//! tape are added by later milestones (see `plan.md`).
//!
//! | address | write | read |
//! |---|---|---|
//! | `FE00` | interrupt enable | interrupt status |
//! | `FE02` | screen start, bits 7-5 = address bits 8-6 | |
//! | `FE03` | screen start, bits 5-0 = address bits 14-9 | |
//! | `FE04` | cassette data shift register | the same |
//! | `FE05` | clear interrupts (bits 4-6), ROM page (bits 0-3) | |
//! | `FE06` | counter: sound pitch and tape baud rate | |
//! | `FE07` | caps LED, motor, display mode, sound/tape mode | |
//! | `FE08-FE0F` | palette | |
//!
//! Only the bottom four address bits are decoded: `FE15` is `FE05`.

pub mod display;
pub mod interrupts;
pub mod serial;
pub mod video;

use serde::{Deserialize, Serialize};

use self::display::Display;
use self::interrupts::{DISPLAY_END, Interrupts, RECEIVE_FULL, RTC};
use self::serial::{Serial, SerialIo, SerialOutput};
use self::video::{DisplayMode, Raster, RasterEvents};
use super::memory::RomPage;

/// What the ULA is doing with the cassette and speaker, from `FE07` bits 1-2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommsMode {
    /// The shift register reads the cassette input.
    TapeIn,
    /// The counter drives the speaker.
    #[default]
    Sound,
    /// The shift register writes the cassette output.
    TapeOut,
    /// Unused; neither.
    Off,
}

impl CommsMode {
    fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => CommsMode::TapeIn,
            1 => CommsMode::Sound,
            2 => CommsMode::TapeOut,
            _ => CommsMode::Off,
        }
    }
}

/// The ULA revision decides what a read of a write-only register returns:
/// Issue 4 lets the OS ROM underneath answer, Issue 6 returns `FE` (MAME
/// documents the difference; ElectrEm's author saw the ROM byte).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UlaRevision {
    Issue4,
    #[default]
    Issue6,
}

/// What a tick of the ULA produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickOutput {
    pub events: RasterEvents,
    pub serial: SerialOutput,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ula {
    pub raster: Raster,
    /// The picture being drawn (not saved: it is redrawn every field).
    #[serde(skip)]
    pub display: Display,
    pub interrupts: Interrupts,
    /// The speaker and cassette engine.
    pub serial: Serial,
    pub mode: DisplayMode,
    /// Screen start address bits 14 to 6, as a 9-bit number.
    screen_base: u16,
    /// The palette registers as written, `FE08` to `FE0F`.
    pub palette: [u8; 8],
    /// `FE06`.
    pub counter: u8,
    pub comms: CommsMode,
    pub motor: bool,
    pub caps_led: bool,
    pub rom_page: RomPage,
    /// `FE04`.
    pub data_shift: u8,
    pub revision: UlaRevision,
}

impl Default for Ula {
    fn default() -> Self {
        Self::power_on()
    }
}

impl Ula {
    /// The state at power-on: everything zero, "power-on reset" flagged, in
    /// mode 6 (the Electron's start-up mode).
    pub fn power_on() -> Self {
        Ula {
            raster: Raster::default(),
            display: Display::default(),
            interrupts: Interrupts::power_on(),
            serial: Serial::default(),
            mode: DisplayMode::from_bits(6),
            screen_base: 0,
            palette: [0; 8],
            counter: 0,
            comms: CommsMode::Sound,
            motor: false,
            caps_led: false,
            rom_page: RomPage::default(),
            data_shift: 0,
            revision: UlaRevision::default(),
        }
    }

    /// The BREAK key: the ULA's registers reset but the beam keeps going and
    /// the power-on flag stays clear.
    pub fn reset(&mut self) {
        let keep = (self.raster, self.revision);
        *self = Ula::power_on();
        self.interrupts = Interrupts::default();
        self.raster = keep.0;
        self.revision = keep.1;
    }

    /// Where screen memory starts, as set by `FE02` and `FE03`.
    pub fn screen_start(&self) -> u16 {
        self.screen_base << 6
    }

    /// Advance one tick with nothing playing on the cassette input.
    pub fn tick(&mut self, ram: &[u8]) -> RasterEvents {
        self.tick_io(ram, false).events
    }

    /// Advance one tick (500 ns): the picture is drawn, the beam moves on,
    /// interrupts rise, and the speaker and cassette run. `ram` is main
    /// memory, which the ULA reads to draw; `cas_in` is the level of the
    /// cassette input.
    pub fn tick_io(&mut self, ram: &[u8], cas_in: bool) -> TickOutput {
        let at = self.raster;
        self.display.tick(&at, self.mode, &self.palette, ram);
        let events = self.raster.advance(self.mode);
        if events.new_field {
            self.display.start_field(self.screen_base, self.mode);
        }
        if events.rtc {
            self.interrupts.raise(RTC);
        }
        if events.display_end {
            self.interrupts.raise(DISPLAY_END);
        }
        let mut io = SerialIo {
            mode: self.comms,
            counter: self.counter,
            motor: self.motor,
            data_shift: &mut self.data_shift,
            interrupts: &mut self.interrupts,
        };
        let serial = self.serial.tick(&mut io, cas_in);
        TickOutput { events, serial }
    }

    /// The cassette output level.
    pub fn cas_out(&self) -> bool {
        self.serial.cas_out(self.data_shift)
    }

    pub fn irq(&self) -> bool {
        self.interrupts.irq()
    }

    /// Read a register. `os_byte` is what the OS ROM holds at the address,
    /// for the Issue 4 behaviour on registers that cannot be read.
    pub fn read(&mut self, addr: u16, os_byte: u8) -> u8 {
        match addr & 0xF {
            0x0 => self.interrupts.read_status(),
            0x4 => {
                self.interrupts.clear_receive_full();
                self.data_shift
            }
            _ => match self.revision {
                UlaRevision::Issue4 => os_byte,
                UlaRevision::Issue6 => 0xFE,
            },
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        match addr & 0xF {
            0x0 => self.interrupts.write_enable(value),
            0x2 => self.screen_base = (self.screen_base & !0x7) | (value >> 5) as u16,
            0x3 => self.screen_base = (self.screen_base & 0x7) | (((value & 0x3F) as u16) << 3),
            0x4 => {
                self.data_shift = value;
                self.interrupts.clear_transmit_empty();
            }
            0x5 => {
                self.interrupts.write_clear(value);
                self.rom_page.write(value);
            }
            0x6 => self.counter = value,
            0x7 => {
                self.caps_led = value & 0x80 != 0;
                self.motor = value & 0x40 != 0;
                self.mode = DisplayMode::from_bits(value >> 3);
                self.comms = CommsMode::from_bits(value >> 1);
                // A quirk: entering tape output mode raises "receive full".
                // Southern Belle depends on it.
                if self.comms == CommsMode::TapeOut {
                    self.interrupts.raise(RECEIVE_FULL);
                }
            }
            0x8..=0xF => self.palette[(addr & 7) as usize] = value,
            _ => {} // FE01 does nothing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_are_decoded_on_the_low_nibble_only() {
        let mut ula = Ula::power_on();
        ula.write(0xFE16, 0x42); // FE06's alias
        assert_eq!(ula.counter, 0x42);
        ula.write(0xFEF6, 0x43);
        assert_eq!(ula.counter, 0x43);
    }

    #[test]
    fn screen_start_address_is_assembled_from_fe02_and_fe03() {
        let mut ula = Ula::power_on();
        ula.write(0xFE03, 0x30); // address bits 14-9 = 0b110000 -> 0x6000
        ula.write(0xFE02, 0x00);
        assert_eq!(ula.screen_start(), 0x6000);
        ula.write(0xFE02, 0xE0); // bits 8-6 = 0b111
        assert_eq!(ula.screen_start(), 0x61C0);
        ula.write(0xFE03, 0x2D);
        assert_eq!(ula.screen_start(), 0x5BC0);
        ula.write(0xFE03, 0xFF);
        assert_eq!(
            ula.screen_start(),
            0x7FC0,
            "bits 6 and 7 of FE03 are unused"
        );
        ula.write(0xFE02, 0x1F);
        assert_eq!(
            ula.screen_start(),
            0x7E00,
            "low five bits of FE02 are unused"
        );
    }

    #[test]
    fn fe05_clears_interrupts_and_pages_roms_together() {
        let mut ula = Ula::power_on();
        ula.interrupts.raise(RTC);
        ula.write(0xFE05, 0x2C); // clear RTC, page ROM 12
        assert_eq!(ula.interrupts.peek_status() & 0x08, 0);
        assert_eq!(ula.rom_page.number(), 12);
    }

    #[test]
    fn fe07_sets_the_mode_leds_and_comms() {
        let mut ula = Ula::power_on();
        ula.write(0xFE07, 0b1101_0100); // caps, motor, mode 2, comms = TapeOut
        assert!(ula.caps_led && ula.motor);
        assert_eq!(ula.mode.number(), 2);
        assert_eq!(ula.comms, CommsMode::TapeOut);
        ula.write(0xFE07, 0b0011_1000 | 0b010); // mode 7 (= 4), sound
        assert_eq!(ula.mode.number(), 4);
        assert_eq!(ula.comms, CommsMode::Sound);
        assert!(!ula.caps_led && !ula.motor);
    }

    #[test]
    fn entering_tape_output_mode_raises_receive_full() {
        let mut ula = Ula::power_on();
        ula.write(0xFE07, 0b0011_0010); // sound mode
        assert_eq!(ula.interrupts.peek_status() & 0x10, 0);
        ula.write(0xFE07, 0b0011_0100); // tape out
        assert_eq!(ula.interrupts.peek_status() & 0x10, 0x10);
        // Reading the data register clears it.
        ula.read(0xFE04, 0);
        assert_eq!(ula.interrupts.peek_status() & 0x10, 0);
    }

    #[test]
    fn palette_registers_store_what_was_written() {
        let mut ula = Ula::power_on();
        for i in 0..8u16 {
            ula.write(0xFE08 + i, 0x10 + i as u8);
        }
        assert_eq!(
            ula.palette,
            [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17]
        );
    }

    #[test]
    fn data_register_round_trip_and_interrupt_clears() {
        let mut ula = Ula::power_on();
        ula.interrupts.raise(interrupts::TRANSMIT_EMPTY);
        ula.write(0xFE04, 0x5A);
        assert_eq!(
            ula.interrupts.peek_status() & 0x20,
            0,
            "writing clears TX empty"
        );
        assert_eq!(ula.read(0xFE04, 0), 0x5A);
    }

    #[test]
    fn unreadable_registers_depend_on_the_ula_revision() {
        let mut ula = Ula::power_on();
        assert_eq!(ula.read(0xFE02, 0x77), 0xFE);
        ula.revision = UlaRevision::Issue4;
        assert_eq!(ula.read(0xFE02, 0x77), 0x77);
        assert_eq!(ula.read(0xFE0F, 0x12), 0x12);
    }

    #[test]
    fn interrupt_register_reads() {
        let mut ula = Ula::power_on();
        assert_eq!(ula.read(0xFE00, 0), 0x82, "power-on bit");
        assert_eq!(ula.read(0xFE00, 0), 0x80, "cleared by the first read");
        ula.write(0xFE00, 0x08);
        ula.interrupts.raise(RTC);
        assert!(ula.irq());
        assert_eq!(ula.read(0xFE00, 0), 0x89);
    }

    #[test]
    fn ticking_raises_the_rtc_interrupt_on_line_99() {
        let mut ula = Ula::power_on();
        let mut ticks = 0u64;
        while !ula.interrupts.peek_status() & 0x08 != 0 {
            ula.tick(&[0; 0x8000]);
            ticks += 1;
        }
        assert_eq!(ticks, 99 * 128);
    }

    #[test]
    fn break_resets_the_registers_but_not_the_beam_or_the_revision() {
        let mut ula = Ula::power_on();
        ula.revision = UlaRevision::Issue4;
        ula.write(0xFE05, 0x03);
        ula.write(0xFE00, 0x7C);
        for _ in 0..1000 {
            ula.tick(&[0; 0x8000]);
        }
        let beam = ula.raster;
        ula.reset();
        assert_eq!(ula.rom_page.number(), 0);
        assert_eq!(ula.interrupts.enable(), 0);
        assert_eq!(ula.raster, beam);
        assert_eq!(ula.revision, UlaRevision::Issue4);
        assert_eq!(ula.read(0xFE00, 0) & 2, 0, "no power-on flag after BREAK");
    }
}
