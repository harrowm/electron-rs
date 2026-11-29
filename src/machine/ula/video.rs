//! The ULA's video timing: where the beam is, and what the display looks like.
//!
//! One scanline is 128 ticks (64 microseconds). A field is 312 lines, then
//! the next is 313: together the 625 lines of a PAL frame, so a field lasts
//! 312.5 lines = 40,000 ticks on average, exactly 50 Hz. (Real captures of
//! two Electrons show this; see `tests/hardware_timing.rs`.)
//!
//! Line 0 is the first line of the picture and tick 0 is where its pixels
//! start (this follows ElectronULA.vhd, whose counters start there). The
//! picture is 640 pixels = ticks 0 to 79 of each line; hsync is later.

use serde::{Deserialize, Serialize};

use crate::machine::timing::TICKS_PER_LINE;

/// Lines in the two fields of a frame.
pub const LINES_FIELD_0: u32 = 312;
pub const LINES_FIELD_1: u32 = 313;

/// Ticks of each line during which pixels are produced (640 pixels / 8).
pub const DISPLAY_TICKS: u32 = 80;

/// The 50 Hz real-time-clock interrupt comes on this line, at the start of
/// the line (field 0) or half way along it (field 1): so exactly 40,000 ticks
/// apart.
pub const RTC_LINE: u32 = 99;
const RTC_TICK_FIELD_1: u32 = TICKS_PER_LINE / 2;

/// The end-of-display interrupt comes on the last picture line (255 in
/// graphics modes, 249 in the text modes 3 and 6) at this tick. The VHDL puts
/// it at the start of hsync, tick 96; real captures put it about 1.9 ticks
/// (15 sixteenths of a microsecond) later, so it is tick 98 here.
pub const DISPLAY_END_TICK: u32 = 98;
pub const DISPLAY_END_LINE_GRAPHICS: u32 = 255;
pub const DISPLAY_END_LINE_TEXT: u32 = 249;

/// The seven display modes the ULA can be asked for (`FE07` bits 3 to 5).
/// There is no mode 7 in hardware: the ULA treats it as mode 4 (the OS fakes
/// teletext in software).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMode(u8);

impl DisplayMode {
    /// From the three mode bits of `FE07`.
    pub fn from_bits(bits: u8) -> Self {
        match bits & 7 {
            7 => DisplayMode(4),
            n => DisplayMode(n),
        }
    }

    pub fn number(self) -> u8 {
        self.0
    }

    /// Modes 3 and 6: character rows of ten lines, the last two blank.
    pub fn is_text(self) -> bool {
        matches!(self.0, 3 | 6)
    }

    /// Modes 4, 5 and 6: 40 bytes a line, so the ULA leaves RAM slots free.
    pub fn is_40_column(self) -> bool {
        matches!(self.0, 4..=6)
    }

    /// Pixel lines the ULA draws per character row (8, or 10 in text modes).
    pub fn row_lines(self) -> u32 {
        if self.is_text() { 10 } else { 8 }
    }

    /// Lines of the picture: 256, or 250 in text modes.
    pub fn picture_lines(self) -> u32 {
        if self.is_text() { 250 } else { 256 }
    }

    /// Where the screen memory starts at least: an address of 0 is replaced
    /// by this, and the address counter wraps back to it.
    pub fn base_address(self) -> u16 {
        match self.0 {
            0..=2 => 0x3000,
            3 => 0x4000,
            4 | 5 => 0x5800,
            _ => 0x6000,
        }
    }
}

/// What happened when the raster advanced by one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterEvents {
    /// The 50 Hz real-time-clock interrupt condition began.
    pub rtc: bool,
    /// The end-of-display interrupt condition began.
    pub display_end: bool,
    /// A new line began.
    pub new_line: bool,
    /// A new field began (line 0, tick 0).
    pub new_field: bool,
}

/// The beam position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Raster {
    /// Tick within the line, 0 to 127.
    pub tick: u32,
    /// Line within the field.
    pub line: u32,
    /// 0 for the 312-line field, 1 for the 313-line one.
    pub field: u32,
    /// Line within the current character row (0 to 7, or 0 to 9 in text).
    pub row_line: u32,
}

impl Raster {
    pub fn lines_in_field(&self) -> u32 {
        if self.field == 0 {
            LINES_FIELD_0
        } else {
            LINES_FIELD_1
        }
    }

    /// Move on by one tick, saying what began.
    pub fn advance(&mut self, mode: DisplayMode) -> RasterEvents {
        let mut events = RasterEvents::default();
        self.tick += 1;
        if self.tick == TICKS_PER_LINE {
            self.tick = 0;
            events.new_line = true;
            if self.line + 1 == self.lines_in_field() {
                self.line = 0;
                self.field ^= 1;
                self.row_line = 0;
                events.new_field = true;
            } else {
                self.line += 1;
                self.row_line = if self.row_line + 1 >= mode.row_lines() {
                    0
                } else {
                    self.row_line + 1
                };
            }
        }
        let rtc_tick = if self.field == 0 { 0 } else { RTC_TICK_FIELD_1 };
        events.rtc = self.line == RTC_LINE && self.tick == rtc_tick;
        let display_end_line = if mode.is_text() {
            DISPLAY_END_LINE_TEXT
        } else {
            DISPLAY_END_LINE_GRAPHICS
        };
        events.display_end = self.line == display_end_line && self.tick == DISPLAY_END_TICK;
        events
    }

    /// Is the ULA reading all the RAM slots at this position? That is: in the
    /// display window of a picture line, in an 80-byte mode (0 to 3), and not
    /// in the blank bottom two lines of a text row.
    pub fn contended(&self, mode: DisplayMode) -> bool {
        !mode.is_40_column()
            && self.tick < DISPLAY_TICKS
            && self.line < mode.picture_lines()
            && self.row_line < 8
    }

    /// Whether the display is using every RAM slot `ticks_ahead` ticks from
    /// now, assuming the mode stays as it is (the CPU is stopped while it
    /// waits, so it cannot change it).
    pub fn contended_after(&self, ticks_ahead: u64, mode: DisplayMode) -> bool {
        let mut position = *self;
        // Waits are under a line long, so this loop is short; and in the
        // 40-column modes there is nothing to look for.
        if mode.is_40_column() {
            return false;
        }
        for _ in 0..ticks_ahead {
            position.advance(mode);
        }
        position.contended(mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(raster: &mut Raster, mode: DisplayMode, ticks: u64) -> Vec<(u64, RasterEvents)> {
        let mut events = Vec::new();
        for t in 1..=ticks {
            let e = raster.advance(mode);
            if e != RasterEvents::default() && (e.rtc || e.display_end || e.new_field) {
                events.push((t, e));
            }
        }
        events
    }

    #[test]
    fn fields_alternate_between_312_and_313_lines() {
        let mode = DisplayMode::from_bits(4);
        let mut raster = Raster::default();
        let new_fields: Vec<u64> = run(&mut raster, mode, 80_000 * 2)
            .iter()
            .filter(|(_, e)| e.new_field)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(
            new_fields,
            [39_936, 80_000, 119_936, 160_000],
            "312 then 313 lines, repeating: 625 lines = 80,000 ticks"
        );
    }

    #[test]
    fn rtc_interrupt_is_exactly_40000_ticks_apart() {
        let mut raster = Raster::default();
        let mode = DisplayMode::from_bits(4);
        let rtc: Vec<u64> = run(&mut raster, mode, 200_000)
            .iter()
            .filter(|(_, e)| e.rtc)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(rtc.len(), 5);
        for pair in rtc.windows(2) {
            assert_eq!(pair[1] - pair[0], 40_000, "50 Hz exactly");
        }
    }

    #[test]
    fn display_end_alternates_312_and_313_lines_apart() {
        let mut raster = Raster::default();
        let mode = DisplayMode::from_bits(4);
        let ends: Vec<u64> = run(&mut raster, mode, 200_000)
            .iter()
            .filter(|(_, e)| e.display_end)
            .map(|(t, _)| *t)
            .collect();
        let gaps: Vec<u64> = ends.windows(2).map(|p| p[1] - p[0]).collect();
        assert_eq!(&gaps[..4], &[39_936, 40_064, 39_936, 40_064]);
    }

    #[test]
    fn text_modes_end_the_display_six_lines_sooner() {
        let count_to_first = |mode: u8| {
            let mut raster = Raster::default();
            let mode = DisplayMode::from_bits(mode);
            run(&mut raster, mode, 40_000)
                .iter()
                .find(|(_, e)| e.display_end)
                .map(|(t, _)| *t)
                .unwrap()
        };
        assert_eq!(count_to_first(4) - count_to_first(6), 6 * 128);
        assert_eq!(count_to_first(0), count_to_first(4));
        assert_eq!(count_to_first(3), count_to_first(6));
    }

    #[test]
    fn mode_7_is_mode_4_and_modes_have_the_documented_shape() {
        assert_eq!(DisplayMode::from_bits(7).number(), 4);
        let shapes: Vec<_> = (0..7)
            .map(|n| {
                let m = DisplayMode::from_bits(n);
                (m.is_text(), m.is_40_column(), m.base_address())
            })
            .collect();
        assert_eq!(
            shapes,
            [
                (false, false, 0x3000),
                (false, false, 0x3000),
                (false, false, 0x3000),
                (true, false, 0x4000),
                (false, true, 0x5800),
                (false, true, 0x5800),
                (true, true, 0x6000),
            ]
        );
    }

    #[test]
    fn contention_covers_80_ticks_of_picture_lines_in_80_byte_modes_only() {
        let mode0 = DisplayMode::from_bits(0);
        let mode4 = DisplayMode::from_bits(4);
        let mut r = Raster::default();
        assert!(r.contended(mode0));
        assert!(!r.contended(mode4));
        r.tick = 79;
        assert!(r.contended(mode0));
        r.tick = 80;
        assert!(!r.contended(mode0));
        r.tick = 5;
        r.line = 256; // below the picture
        assert!(!r.contended(mode0));
    }

    #[test]
    fn text_mode_3_is_not_contended_in_the_two_blank_lines_of_each_row() {
        let mode3 = DisplayMode::from_bits(3);
        let mut r = Raster::default();
        let mut contended_lines = 0;
        for _ in 0..(10 * 128) {
            // sample once per line at tick 5
            if r.tick == 5 && r.contended(mode3) {
                contended_lines += 1;
            }
            r.advance(mode3);
        }
        assert_eq!(contended_lines, 8, "8 of every 10 lines");
    }

    #[test]
    fn contended_after_looks_ahead_across_the_end_of_a_line() {
        let mode0 = DisplayMode::from_bits(0);
        let r = Raster {
            tick: 127,
            line: 10,
            field: 0,
            row_line: 2,
        };
        assert!(!r.contended_after(0, mode0));
        assert!(r.contended_after(1, mode0), "tick 0 of the next line");
        assert!(r.contended_after(80, mode0), "tick 79");
        assert!(!r.contended_after(81, mode0));
    }
}
