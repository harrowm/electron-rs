//! The ULA's serial engine: the speaker, and the cassette in and out.
//!
//! One 16-bit counter, running at the 16 MHz pixel clock, does all three
//! jobs, depending on the mode (`FE07` bits 1-2):
//!
//! * **Sound**: it counts down from `FE06 x 256` to zero, and the speaker
//!   flips each time it reaches zero. So the speaker's note is a square wave
//!   of 16 MHz / (2 x (256 x S + 1)): 269 Hz for the S = 116 the OS writes
//!   for middle C. (The Advanced User Guide says 1 MHz / (16 x (S + 1)) for
//!   what is the flip rate; the VHDL, which we follow, differs by a few
//!   percent. S of 0 or 1 give a note too high to hear: a speaker toggle.)
//! * **Cassette in**: it measures how long the tape signal stays high. A
//!   pulse over 5000 clocks (about 1200 Hz) is a 0 bit, a shorter one (2400
//!   Hz) a 1 bit; a run of short pulses is the leader tone.
//! * **Cassette out**: it free-runs so that its bit 12 is a 2400 Hz square
//!   wave and bit 13 a 1200 Hz one, and a transmitter state machine, stepping
//!   once per 1200 baud bit, chooses which of them goes out.
//!
//! This follows ElectronULA.vhd (hoglet67) cycle by cycle, 8 cycles per tick.

use serde::{Deserialize, Serialize};

use super::CommsMode;
use super::interrupts::{HIGH_TONE, Interrupts, RECEIVE_FULL, TRANSMIT_EMPTY};

/// Pulses shorter than this are noise (in 16 MHz clocks).
const MIN_PULSE: u16 = 500;
/// A high pulse longer than this is a 1200 Hz one (a 0 bit).
const LONG_PULSE: u16 = 5000;
/// Clocks per tick.
const CLOCKS: u32 = 8;

/// What the transmitter did, for a tape recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxEvent {
    /// A stretch of leader tone, in cycles of 2400 Hz.
    Tone { cycles: u32 },
    /// A byte was sent (after its start bit, before its stop bit).
    Byte(u8),
}

/// What the serial engine reads and changes in the rest of the ULA.
pub struct SerialIo<'a> {
    pub mode: CommsMode,
    /// `FE06`.
    pub counter: u8,
    pub motor: bool,
    /// `FE04`.
    pub data_shift: &'a mut u8,
    pub interrupts: &'a mut Interrupts,
}

/// What one tick produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SerialOutput {
    /// Of the tick's 8 clocks, how many the speaker was high.
    pub speaker_high: u8,
    pub tx: Option<TxEvent>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Serial {
    general: u16,
    speaker: bool,
    /// The cassette input, delayed through the ULA's three flip-flops.
    cas_in: [bool; 3],
    in_data: bool,
    in_tone: bool,
    ignore_next: bool,
    in_bits: u8,
    out_bits: u8,
    // Recording: bits of the byte being sent, and idle (tone) time.
    tx_bits: u8,
    tx_byte: u8,
    tx_idle: u32,
    /// A byte was just sent: its stop bit is in the idle time that follows.
    after_byte: bool,
}

impl Serial {
    pub fn speaker(&self) -> bool {
        self.speaker
    }

    /// The cassette output level: which of the two square waves goes out.
    pub fn cas_out(&self, data_shift: u8) -> bool {
        let sending_zero = self.out_bits == 9 || (self.out_bits > 0 && data_shift & 1 == 0);
        let bit = if sending_zero { 13 } else { 12 };
        self.general >> bit & 1 != 0
    }

    /// Run one tick (8 clocks). `cas_in` is the cassette input level.
    pub fn tick(&mut self, io: &mut SerialIo, cas_in: bool) -> SerialOutput {
        let mut out = SerialOutput::default();
        for _ in 0..CLOCKS {
            self.clock(io, cas_in, &mut out);
            out.speaker_high += self.speaker as u8;
        }
        out
    }

    fn clock(&mut self, io: &mut SerialIo, cas_in: bool, out: &mut SerialOutput) {
        let general = self.general; // every register below sees the old values
        let [_, in2, in3] = self.cas_in;
        // The counter.
        match io.mode {
            CommsMode::TapeIn => {
                self.general = if in2 { general.wrapping_add(1) } else { 0 };
            }
            CommsMode::Sound => {
                if general == 0 {
                    self.general = (io.counter as u16) << 8;
                    self.speaker = !self.speaker;
                } else {
                    self.general = general - 1;
                }
            }
            CommsMode::TapeOut => {
                self.general = if general & 0xFFF == 0 {
                    general.wrapping_sub(0x301)
                } else {
                    general - 1
                };
            }
            CommsMode::Off => {}
        }
        // The input through its flip-flops.
        self.cas_in = [cas_in, self.cas_in[0], self.cas_in[1]];
        if io.mode == CommsMode::TapeIn && io.motor {
            if in3 && !in2 && general > MIN_PULSE {
                self.pulse(general, io);
            }
        } else {
            self.in_data = false;
            self.in_tone = false;
            self.in_bits = 0;
            self.ignore_next = false;
        }
        // The transmitter, which steps once per 1200 baud bit.
        if general & 0x3FFF == 0 {
            self.transmit_step(io, out);
        }
        if io.mode == CommsMode::TapeOut && io.motor && self.out_bits == 0 {
            self.tx_idle += 1;
        }
    }

    /// A falling edge: `length` is how long the signal was high.
    fn pulse(&mut self, length: u16, io: &mut SerialIo) {
        let long = length > LONG_PULSE;
        if !self.in_data && !self.in_tone && !long {
            // Leader tone detected.
            self.in_tone = true;
            self.in_bits = 0;
            io.interrupts.raise(HIGH_TONE);
        } else if !self.in_data && self.in_tone && long {
            // The start bit.
            self.in_data = true;
            self.in_tone = false;
            self.in_bits = 0;
        } else if self.in_data && self.ignore_next {
            // The second pulse of a 2400 Hz bit.
            self.ignore_next = false;
        } else if self.in_data && self.in_bits < 9 {
            if self.in_bits < 8 {
                *io.data_shift = if long { 0 } else { 0x80 } | *io.data_shift >> 1;
                if self.in_bits == 7 {
                    io.interrupts.raise(RECEIVE_FULL);
                }
            }
            self.ignore_next = !long;
            self.in_bits += 1;
        } else if self.in_data && self.in_bits == 9 {
            if long {
                // The next start bit.
                self.in_bits = 0;
            } else {
                // Back to leader tone.
                self.in_data = false;
                self.in_tone = true;
                self.in_bits = 0;
                io.interrupts.raise(HIGH_TONE);
            }
        }
    }

    fn transmit_step(&mut self, io: &mut SerialIo, out: &mut SerialOutput) {
        let recording = io.mode == CommsMode::TapeOut && io.motor;
        if self.out_bits == 0 {
            // Wait for transmit-empty to be cleared (by a write to FE04).
            if io.interrupts.peek_status() & TRANSMIT_EMPTY == 0 {
                // Idle time is leader tone, except that the first two cycles
                // after a byte are that byte's own stop bit (the player adds
                // them back), so a byte sent straight after another leaves
                // no tone between them, as on a real tape.
                let cycles = (self.tx_idle + 3333) / 6667;
                let cycles = cycles.saturating_sub(if self.after_byte { 2 } else { 0 });
                if recording && cycles > 0 {
                    out.tx = Some(TxEvent::Tone { cycles });
                }
                self.after_byte = false;
                self.tx_idle = 0;
                self.out_bits = 9;
                self.tx_bits = 0;
                self.tx_byte = 0;
            }
        } else {
            if self.out_bits == 1 {
                io.interrupts.raise(TRANSMIT_EMPTY);
            }
            if io.mode == CommsMode::TapeOut && self.out_bits != 9 {
                if recording {
                    self.tx_byte |= (*io.data_shift & 1) << self.tx_bits;
                    self.tx_bits += 1;
                    if self.tx_bits == 8 {
                        out.tx = Some(TxEvent::Byte(self.tx_byte));
                        self.after_byte = true;
                    }
                }
                *io.data_shift = 0x80 | *io.data_shift >> 1;
            }
            self.out_bits -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A serial engine with its surroundings, for driving by hand.
    struct Rig {
        serial: Serial,
        interrupts: Interrupts,
        data_shift: u8,
        counter: u8,
        mode: CommsMode,
        motor: bool,
    }

    impl Rig {
        fn new(mode: CommsMode) -> Self {
            Rig {
                serial: Serial::default(),
                interrupts: Interrupts::default(),
                data_shift: 0,
                counter: 0,
                mode,
                motor: true,
            }
        }

        fn tick(&mut self, cas_in: bool) -> SerialOutput {
            let mut io = SerialIo {
                mode: self.mode,
                counter: self.counter,
                motor: self.motor,
                data_shift: &mut self.data_shift,
                interrupts: &mut self.interrupts,
            };
            self.serial.tick(&mut io, cas_in)
        }
    }

    #[test]
    fn the_speaker_flips_every_256_s_plus_1_clocks() {
        let mut rig = Rig::new(CommsMode::Sound);
        rig.counter = 3; // 769 clocks between flips
        let mut flips = 0u32;
        let mut last = rig.serial.speaker();
        let ticks = 769 * 40 / 8 + 1;
        for _ in 0..ticks {
            rig.tick(false);
            if rig.serial.speaker() != last {
                flips += 1;
                last = rig.serial.speaker();
            }
        }
        // The first flip is immediate (the counter starts at 0), then every 769 clocks.
        assert!((40..=41).contains(&flips), "{flips} flips");
    }

    #[test]
    fn the_note_for_middle_c_is_about_269_hz() {
        // FE06 = 116, as the OS writes for pitch 53.
        let mut rig = Rig::new(CommsMode::Sound);
        rig.counter = 116;
        let mut flips = 0u32;
        let mut last = rig.serial.speaker();
        for _ in 0..2_000_000 {
            // one second of ticks
            rig.tick(false);
            if rig.serial.speaker() != last {
                flips += 1;
                last = rig.serial.speaker();
            }
        }
        let hz = flips as f64 / 2.0;
        assert!((268.0..=270.5).contains(&hz), "{hz} Hz");
    }

    #[test]
    fn counter_values_0_and_1_make_a_speaker_too_fast_to_hear() {
        for counter in [0, 1] {
            let mut rig = Rig::new(CommsMode::Sound);
            rig.counter = counter;
            let mut high = 0u32;
            for _ in 0..1000 {
                high += rig.tick(false).speaker_high as u32;
            }
            // Flipping every 1 or 257 clocks: about half the time high.
            let fraction = high as f64 / 8000.0;
            assert!(
                (0.3..=0.7).contains(&fraction),
                "counter {counter}: {fraction} of the time high"
            );
        }
        let mut rig = Rig::new(CommsMode::Sound);
        rig.counter = 0;
        let out = rig.tick(false);
        assert_eq!(out.speaker_high, 4, "flipping every clock: half of 8");
    }

    #[test]
    fn the_speaker_holds_still_outside_sound_mode() {
        let mut rig = Rig::new(CommsMode::TapeIn);
        rig.motor = false;
        rig.counter = 5;
        for _ in 0..10_000 {
            assert_eq!(rig.tick(false).speaker_high, 0);
        }
    }

    /// Feed the receiver a tone of `cycles` 2400 Hz cycles.
    fn leader(rig: &mut Rig, cycles: u32) {
        for _ in 0..cycles {
            for _ in 0..417 {
                rig.tick(true);
            }
            for _ in 0..417 {
                rig.tick(false);
            }
        }
    }

    /// One bit as pulses: a 1 is two 2400 Hz cycles, a 0 one 1200 Hz cycle.
    fn bit(rig: &mut Rig, one: bool) {
        let (cycles, half) = if one { (2, 417) } else { (1, 833) };
        for _ in 0..cycles {
            for _ in 0..half {
                rig.tick(true);
            }
            for _ in 0..half {
                rig.tick(false);
            }
        }
    }

    fn byte(rig: &mut Rig, value: u8) {
        bit(rig, false); // start
        for i in 0..8 {
            bit(rig, value >> i & 1 != 0);
        }
        bit(rig, true); // stop
    }

    #[test]
    fn a_tape_in_leader_raises_high_tone_and_bytes_arrive_through_fe04() {
        let mut rig = Rig::new(CommsMode::TapeIn);
        leader(&mut rig, 20);
        assert_ne!(
            rig.interrupts.peek_status() & HIGH_TONE,
            0,
            "leader tone detected"
        );
        let mut received = Vec::new();
        for value in [0x2A, 0xC3, 0x00, 0xFF, 0x81] {
            byte(&mut rig, value);
            assert_ne!(
                rig.interrupts.peek_status() & RECEIVE_FULL,
                0,
                "byte {value:02X} arrived"
            );
            received.push(rig.data_shift);
            rig.interrupts.clear_receive_full();
        }
        assert_eq!(received, [0x2A, 0xC3, 0x00, 0xFF, 0x81]);
    }

    #[test]
    fn the_receiver_does_nothing_with_the_motor_off_or_in_the_wrong_mode() {
        for (mode, motor) in [(CommsMode::TapeIn, false), (CommsMode::Sound, true)] {
            let mut rig = Rig::new(mode);
            rig.motor = motor;
            leader(&mut rig, 20);
            byte(&mut rig, 0x55);
            assert_eq!(rig.interrupts.peek_status() & (HIGH_TONE | RECEIVE_FULL), 0);
        }
    }

    #[test]
    fn short_noise_pulses_are_ignored() {
        let mut rig = Rig::new(CommsMode::TapeIn);
        for _ in 0..50 {
            for _ in 0..10 {
                rig.tick(true); // 80 clocks high: under the 500 threshold
            }
            for _ in 0..10 {
                rig.tick(false);
            }
        }
        assert_eq!(rig.interrupts.peek_status() & HIGH_TONE, 0);
    }

    #[test]
    fn a_long_gap_in_the_data_returns_to_waiting_for_a_leader() {
        let mut rig = Rig::new(CommsMode::TapeIn);
        leader(&mut rig, 20);
        byte(&mut rig, 0x11);
        // After the stop bit, a short pulse means "tone again", not a start bit.
        rig.interrupts.write_clear(0x40);
        leader(&mut rig, 5);
        assert_ne!(rig.interrupts.peek_status() & HIGH_TONE, 0);
    }

    #[test]
    fn tape_out_idle_is_a_2400_hz_tone() {
        let mut rig = Rig::new(CommsMode::TapeOut);
        rig.interrupts.raise(TRANSMIT_EMPTY); // nothing to send
        let mut edges = 0u32;
        let mut last = rig.serial.cas_out(rig.data_shift);
        for _ in 0..2_000_000 {
            rig.tick(false);
            let level = rig.serial.cas_out(rig.data_shift);
            if level != last {
                edges += 1;
                last = level;
            }
        }
        // 2400 Hz = 4800 edges a second.
        assert!((4780..=4820).contains(&edges), "{edges} edges");
    }

    #[test]
    fn the_transmitter_sends_a_byte_and_reports_it() {
        let mut rig = Rig::new(CommsMode::TapeOut);
        rig.interrupts.raise(TRANSMIT_EMPTY);
        // Idle for a while: a tone.
        let mut events = Vec::new();
        for _ in 0..100_000 {
            events.extend(rig.tick(false).tx);
        }
        // The OS writes a byte to FE04, which clears transmit-empty.
        rig.data_shift = 0xA5;
        rig.interrupts.clear_transmit_empty();
        for _ in 0..40_000 {
            events.extend(rig.tick(false).tx);
        }
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, TxEvent::Byte(_)))
                .collect::<Vec<_>>(),
            [&TxEvent::Byte(0xA5)]
        );
        let tone = events.iter().find_map(|e| match e {
            TxEvent::Tone { cycles } => Some(*cycles),
            _ => None,
        });
        assert!(
            tone.unwrap() > 100,
            "a leader of {tone:?} cycles came first"
        );
        assert_ne!(
            rig.interrupts.peek_status() & TRANSMIT_EMPTY,
            0,
            "transmit-empty is raised again so the OS can send the next byte"
        );
    }

    #[test]
    fn nothing_is_reported_unless_the_motor_runs() {
        let mut rig = Rig::new(CommsMode::TapeOut);
        rig.motor = false;
        rig.data_shift = 0x42;
        for _ in 0..50_000 {
            assert_eq!(rig.tick(false).tx, None);
        }
    }

    #[test]
    fn cas_out_picks_the_slow_wave_for_zero_bits() {
        let mut serial = Serial {
            general: 0x2000,
            out_bits: 9,
            ..Serial::default()
        };
        assert!(serial.cas_out(0xFF), "the start bit uses bit 13");
        serial.out_bits = 4;
        serial.general = 0x1000;
        assert!(serial.cas_out(0xFF), "a 1 data bit uses bit 12");
        assert!(!serial.cas_out(0x00), "a 0 data bit uses bit 13");
        serial.out_bits = 0;
        assert!(serial.cas_out(0x00), "idle uses bit 12");
    }
}
