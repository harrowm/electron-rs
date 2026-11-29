//! The ULA's five interrupt sources, and the status and enable registers.
//!
//! `FE00` is two registers: reading gives the status, writing sets the enable
//! mask. Status bits (the same positions in both):
//!
//! | bit | meaning |
//! |---|---|
//! | 7 | always 1 |
//! | 6 | high tone detected (cassette) |
//! | 5 | transmit data register empty |
//! | 4 | receive data register full |
//! | 3 | 50 Hz real-time clock |
//! | 2 | end of the displayed screen |
//! | 1 | power-on reset (cleared by the first read) |
//! | 0 | one of the enabled interrupts is active (the IRQ line) |

use serde::{Deserialize, Serialize};

pub const DISPLAY_END: u8 = 0x04;
pub const RTC: u8 = 0x08;
pub const RECEIVE_FULL: u8 = 0x10;
pub const TRANSMIT_EMPTY: u8 = 0x20;
pub const HIGH_TONE: u8 = 0x40;
const POWER_ON: u8 = 0x02;
/// The five interrupt bits (not the power-on bit or the master bit).
const SOURCES: u8 = 0x7C;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interrupts {
    /// Which sources are active, in the status register's bit positions.
    status: u8,
    /// Which are allowed to pull IRQ low.
    enable: u8,
    power_on: bool,
}

impl Interrupts {
    /// The state after a power-on reset: nothing active, nothing enabled, and
    /// the power-on flag set.
    pub fn power_on() -> Self {
        Interrupts {
            status: 0,
            enable: 0,
            power_on: true,
        }
    }

    /// A source becomes active.
    pub fn raise(&mut self, source: u8) {
        self.status |= source & SOURCES;
    }

    /// Is the IRQ line pulled low?
    pub fn irq(&self) -> bool {
        self.status & self.enable & SOURCES != 0
    }

    /// Read `FE00`. Reading clears the power-on flag (afterwards).
    pub fn read_status(&mut self) -> u8 {
        let value =
            0x80 | self.status | if self.power_on { POWER_ON } else { 0 } | self.irq() as u8;
        self.power_on = false;
        value
    }

    /// Without the side effect, for the debugger.
    pub fn peek_status(&self) -> u8 {
        let mut copy = *self;
        copy.read_status()
    }

    /// Write `FE00`: only bits 2 to 6 are stored.
    pub fn write_enable(&mut self, value: u8) {
        self.enable = value & SOURCES;
    }

    pub fn enable(&self) -> u8 {
        self.enable
    }

    /// Write to `FE05`: bits 4, 5 and 6 clear display end, RTC and high tone.
    pub fn write_clear(&mut self, value: u8) {
        if value & 0x10 != 0 {
            self.status &= !DISPLAY_END;
        }
        if value & 0x20 != 0 {
            self.status &= !RTC;
        }
        if value & 0x40 != 0 {
            self.status &= !HIGH_TONE;
        }
    }

    /// Reading `FE04` (the data register) clears receive-full.
    pub fn clear_receive_full(&mut self) {
        self.status &= !RECEIVE_FULL;
    }

    /// Writing `FE04` clears transmit-empty.
    pub fn clear_transmit_empty(&mut self) {
        self.status &= !TRANSMIT_EMPTY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_pulls_irq_until_enabled() {
        let mut i = Interrupts::power_on();
        i.raise(RTC);
        assert!(!i.irq(), "active but not enabled");
        i.write_enable(RTC);
        assert!(i.irq());
    }

    #[test]
    fn status_has_bit_7_set_and_bit_0_follows_the_irq_line() {
        let mut i = Interrupts::default();
        assert_eq!(i.read_status(), 0x80);
        i.raise(DISPLAY_END);
        assert_eq!(i.read_status(), 0x84, "active, not enabled: bit 0 clear");
        i.write_enable(DISPLAY_END);
        assert_eq!(i.read_status(), 0x85);
    }

    #[test]
    fn power_on_bit_clears_on_the_first_read_only() {
        let mut i = Interrupts::power_on();
        assert_eq!(i.peek_status() & 2, 2, "peeking does not clear it");
        assert_eq!(i.read_status() & 2, 2);
        assert_eq!(i.read_status() & 2, 0);
    }

    #[test]
    fn enable_register_stores_only_bits_2_to_6() {
        let mut i = Interrupts::default();
        i.write_enable(0xFF);
        assert_eq!(i.enable(), 0x7C);
        i.write_enable(0x83);
        assert_eq!(i.enable(), 0);
    }

    #[test]
    fn fe05_clears_display_end_rtc_and_high_tone_only() {
        let mut i = Interrupts::default();
        for s in [DISPLAY_END, RTC, HIGH_TONE, RECEIVE_FULL, TRANSMIT_EMPTY] {
            i.raise(s);
        }
        i.write_clear(0x10);
        assert_eq!(i.peek_status() & 0x7C, 0x78);
        i.write_clear(0x20);
        assert_eq!(i.peek_status() & 0x7C, 0x70);
        i.write_clear(0x40);
        assert_eq!(i.peek_status() & 0x7C, 0x30);
        i.write_clear(0x0F);
        assert_eq!(
            i.peek_status() & 0x7C,
            0x30,
            "low bits are ROM paging, not clears"
        );
    }

    #[test]
    fn data_register_access_clears_the_tape_interrupts() {
        let mut i = Interrupts::default();
        i.raise(RECEIVE_FULL);
        i.raise(TRANSMIT_EMPTY);
        i.clear_receive_full();
        assert_eq!(i.peek_status() & 0x30, 0x20);
        i.clear_transmit_empty();
        assert_eq!(i.peek_status() & 0x30, 0);
    }

    #[test]
    fn raising_an_unknown_bit_does_nothing() {
        let mut i = Interrupts::default();
        i.raise(0x83);
        assert_eq!(i.peek_status(), 0x80);
    }
}
