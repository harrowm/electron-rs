//! The ULA reading screen memory and producing pixels.
//!
//! Every tick (8 pixel clocks of the 16 MHz pixel clock) the ULA produces 8
//! pixels of the 640 across a picture line. It reads one byte per tick in the
//! 80-byte-a-line modes (0 to 3) and one every two ticks in the 40-byte modes
//! (4 to 6, where each pixel is twice as wide).
//!
//! Screen memory is laid out in character cells: the eight bytes of a cell
//! are its eight pixel rows, and the next cell to the right is eight bytes
//! on. So the address counter ("cell") counts in eights and the pixel row
//! within the cell ("row line") supplies the low three address bits. This
//! module follows the address counters of ElectronULA.vhd (hoglet67), which
//! `tests/vhdl_video.rs` checks pixel for pixel:
//!
//! * at the start of every field the counters load the screen start address
//!   (`FE02/FE03`, so a change during a field applies from the next);
//! * the cell counter steps on across the picture, then at hsync it either
//!   rewinds to the start of this character row (for the next pixel row of
//!   it) or, on the row's last line, carries on to the next row;
//! * an address that falls below `0800` (counter overflow past 32K, or a
//!   start address that low) is moved to the mode's own start: the screen
//!   wraps round, and "address 0" means "the default".

use super::video::{DISPLAY_TICKS, DisplayMode, Raster};

/// Pixels across a picture line, and picture lines.
pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 256;

/// The tick of a line at which hsync starts (the counters re-aim then).
const HSYNC_TICK: u32 = 96;

/// Colours as three bits.
pub const RED: u8 = 1;
pub const GREEN: u8 = 2;
pub const BLUE: u8 = 4;

/// For each of the 16 values a pixel can have, which palette register and bit
/// feed red, green and blue (register, bit) each. From the lookup in
/// ElectronULA.vhd. The registers hold the written value inverted.
#[rustfmt::skip]
const PALETTE_MAP: [[(usize, u32); 3]; 16] = [
    [(1, 0), (1, 4), (0, 4)], [(7, 0), (7, 4), (6, 4)],
    [(1, 1), (1, 5), (0, 5)], [(7, 1), (7, 5), (6, 5)],
    [(3, 0), (3, 4), (2, 4)], [(5, 0), (5, 4), (4, 4)],
    [(3, 1), (3, 5), (2, 5)], [(5, 1), (5, 5), (4, 5)],
    [(1, 2), (0, 2), (0, 6)], [(7, 2), (6, 2), (6, 6)],
    [(1, 3), (0, 3), (0, 7)], [(7, 3), (6, 3), (6, 7)],
    [(3, 2), (2, 2), (2, 6)], [(5, 2), (4, 2), (4, 6)],
    [(3, 3), (2, 3), (2, 7)], [(5, 3), (4, 3), (4, 7)],
];

/// The colour (three bits: red 1, green 2, blue 4) of a 4-bit pixel value,
/// through the palette registers as written to `FE08-FE0F`.
pub fn colour_of(pixel: u8, palette: &[u8; 8]) -> u8 {
    let [r, g, b] = PALETTE_MAP[(pixel & 15) as usize];
    let bit = |(reg, bit): (usize, u32)| (!palette[reg] >> bit) & 1;
    bit(r) | bit(g) << 1 | bit(b) << 2
}

/// The 4-bit pixel value for pixel `index` of a byte, in a mode with
/// `bits_per_pixel` of 1, 2 or 4. (Pixels are numbered from the left; in the
/// 2 and 4 bit modes the bits of a pixel are interleaved through the byte.)
pub fn pixel_value(byte: u8, bits_per_pixel: u32, index: u32) -> u8 {
    let bit = |n: u32| (byte >> n) & 1;
    match bits_per_pixel {
        1 => bit(7 - index) << 3,
        2 => bit(7 - index) << 3 | bit(3 - index) << 1,
        _ => bit(7 - index) << 3 | bit(5 - index) << 2 | bit(3 - index) << 1 | bit(1 - index),
    }
}

fn bits_per_pixel(mode: DisplayMode) -> u32 {
    match mode.number() {
        0 | 3 | 4 | 6 => 1,
        1 | 5 => 2,
        _ => 4,
    }
}

/// The picture: one byte per pixel, three colour bits.
#[derive(Clone, Debug)]
pub struct Framebuffer {
    pub pixels: Vec<u8>,
    /// Fields drawn so far.
    pub fields: u64,
}

impl Default for Framebuffer {
    fn default() -> Self {
        Framebuffer {
            pixels: vec![0; WIDTH * HEIGHT],
            fields: 0,
        }
    }
}

impl Framebuffer {
    /// The picture as RGBA bytes (WIDTH x HEIGHT x 4), each colour component
    /// fully on or fully off.
    pub fn to_rgba(&self) -> Vec<u8> {
        let on = |colour: u8, bit: u8| if colour & bit != 0 { 255 } else { 0 };
        self.pixels
            .iter()
            .flat_map(|&c| [on(c, RED), on(c, GREEN), on(c, BLUE), 255])
            .collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Display {
    /// Start of the current character row, in units of 64 bytes (9 bits).
    row_addr: u16,
    /// Address of the current cell, in units of 8 bytes (12 bits).
    cell: u16,
    /// The byte being shown (40-column modes show it for two ticks).
    held: u8,
    pub framebuffer: Framebuffer,
}

impl Display {
    /// Load the start address at the start of a field.
    pub fn start_field(&mut self, screen_base: u16, mode: DisplayMode) {
        self.row_addr = screen_base & 0x1FF;
        self.cell = self.row_addr << 3;
        self.wrap(mode);
        self.framebuffer.fields += 1;
    }

    /// An address below 0800 is moved up to the mode's own start.
    fn wrap(&mut self, mode: DisplayMode) {
        if self.cell < 0x100 {
            self.cell = ((mode.base_address() >> 11) << 8) | (self.cell & 0xFF);
        }
    }

    /// The tick just elapsed was `at`: draw its pixels and move the counters.
    pub fn tick(&mut self, at: &Raster, mode: DisplayMode, palette: &[u8; 8], ram: &[u8]) {
        let narrow = mode.is_40_column();
        let in_picture = at.tick < DISPLAY_TICKS;
        if in_picture {
            let visible = at.line < mode.picture_lines() && at.row_line < 8;
            if visible {
                self.draw(at, mode, palette, ram);
            } else if (at.line as usize) < HEIGHT {
                // Blank (the end of the picture, or the two spare lines of a
                // text row): black, over whatever an earlier mode drew.
                let row = at.line as usize * WIDTH + at.tick as usize * 8;
                self.framebuffer.pixels[row..row + 8].fill(0);
            }
            // The counter steps on through the whole line, seen or not.
            if !narrow || !at.tick.is_multiple_of(2) {
                self.cell = (self.cell + 1) & 0xFFF;
                self.wrap(mode);
            }
        } else if at.tick == HSYNC_TICK {
            let last_line = at.row_line + 1 >= mode.row_lines();
            if last_line {
                self.row_addr = self.cell >> 3;
            } else {
                self.cell = self.row_addr << 3;
                self.wrap(mode);
            }
        }
    }

    fn draw(&mut self, at: &Raster, mode: DisplayMode, palette: &[u8; 8], ram: &[u8]) {
        let narrow = mode.is_40_column();
        if !narrow || at.tick.is_multiple_of(2) {
            let address = (self.cell << 3 | (at.row_line & 7) as u16) as usize;
            self.held = ram[address & 0x7FFF];
        }
        let bpp = bits_per_pixel(mode);
        let row = at.line as usize * WIDTH + at.tick as usize * 8;
        let out = &mut self.framebuffer.pixels[row..row + 8];
        for (clock, pixel) in out.iter_mut().enumerate() {
            let clock = clock as u32;
            // Which pixel of the byte this clock belongs to.
            let index = match (narrow, bpp) {
                (false, 1) => clock,
                (false, 2) => clock / 2,
                (false, _) => clock / 4,
                (true, 1) => (at.tick % 2 * 8 + clock) / 2,
                (true, _) => (at.tick % 2 * 8 + clock) / 4,
            };
            *pixel = colour_of(pixel_value(self.held, bpp, index), palette);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Palette registers (as written) that show pixel value 0 as black and
    /// pixel value 8 (what a set bit gives in a 1 bit per pixel mode) as white.
    fn white_on_black() -> [u8; 8] {
        let mut palette = [0xFF; 8];
        palette[0] = !0b0100_0100; // green and blue of value 8
        palette[1] = !0b0000_0100; // red of value 8
        palette
    }

    #[test]
    fn rgba_conversion() {
        let mut fb = Framebuffer::default();
        fb.pixels[0] = RED;
        fb.pixels[1] = GREEN | BLUE;
        fb.pixels[2] = 7;
        let rgba = fb.to_rgba();
        assert_eq!(rgba.len(), WIDTH * HEIGHT * 4);
        assert_eq!(
            &rgba[..12],
            [255, 0, 0, 255, 0, 255, 255, 255, 255, 255, 255, 255]
        );
        assert_eq!(&rgba[12..16], [0, 0, 0, 255], "black is opaque");
    }

    #[test]
    fn colour_lookup_extremes() {
        // Written 0xFF: stored inverted = 0: no colour bit set: black.
        for pixel in 0..16 {
            assert_eq!(colour_of(pixel, &[0xFF; 8]), 0);
        }
        // Written 0x00: stored inverted = FF: every bit set: white.
        for pixel in 0..16 {
            assert_eq!(colour_of(pixel, &[0x00; 8]), RED | GREEN | BLUE);
        }
        let palette = white_on_black();
        assert_eq!(colour_of(0, &palette), 0);
        assert_eq!(colour_of(8, &palette), RED | GREEN | BLUE);
    }

    #[test]
    fn the_palette_registers_use_six_bits_each() {
        // Even registers (FE08, FE0A, ...) use bits 2-7, odd ones bits 0-5.
        for reg in 0..8usize {
            for bit in 0..8u32 {
                let mut palette = [0xFF; 8];
                palette[reg] &= !(1 << bit);
                let used = (0..16).any(|p| colour_of(p, &palette) != 0);
                let expected = if reg % 2 == 0 { bit >= 2 } else { bit <= 5 };
                assert_eq!(used, expected, "register {reg} bit {bit}");
            }
        }
    }

    #[test]
    fn pixel_values_for_each_depth() {
        // 1 bit per pixel: bit 7 is the leftmost pixel, and sets 1000.
        assert_eq!(pixel_value(0b1000_0000, 1, 0), 0b1000);
        assert_eq!(pixel_value(0b1000_0000, 1, 1), 0);
        assert_eq!(pixel_value(0b0000_0001, 1, 7), 0b1000);
        // 2 bits per pixel: pixel 0 is bits 7 and 3, pixel 3 is bits 4 and 0.
        assert_eq!(pixel_value(0b1000_1000, 2, 0), 0b1010);
        assert_eq!(pixel_value(0b1000_0000, 2, 0), 0b1000);
        assert_eq!(pixel_value(0b0001_0001, 2, 3), 0b1010);
        // 4 bits per pixel: pixel 0 is bits 7, 5, 3, 1; pixel 1 is 6, 4, 2, 0.
        assert_eq!(pixel_value(0b1010_1010, 4, 0), 0b1111);
        assert_eq!(pixel_value(0b1010_1010, 4, 1), 0);
        assert_eq!(pixel_value(0b0101_0101, 4, 1), 0b1111);
        assert_eq!(pixel_value(0b0100_0000, 4, 1), 0b1000);
    }

    #[test]
    fn start_of_field_loads_the_address_and_relocates_low_ones() {
        let m4 = DisplayMode::from_bits(4);
        let mut d = Display::default();
        d.start_field(0x16B, m4); // 0x5AC0
        assert_eq!((d.row_addr, d.cell), (0x16B, 0x16B << 3));
        d.start_field(0, m4);
        assert_eq!(d.cell, 0x5800 >> 3, "address 0 means the mode's start");
        d.start_field(0x10, m4); // 0x0400: still below 0800
        assert_eq!(d.cell, (0x5800 >> 3) | 0x80);
        assert_eq!(d.framebuffer.fields, 3);
    }

    #[test]
    fn a_line_of_mode_0_is_the_bytes_of_the_cells_across() {
        let mode = DisplayMode::from_bits(0);
        let mut ram = vec![0u8; 0x8000];
        for cell in 0..80usize {
            ram[0x3000 + cell * 8] = if cell % 2 == 0 { 0xFF } else { 0x00 };
        }
        let mut d = Display::default();
        d.start_field(0x3000 >> 6, mode);
        let palette = white_on_black();
        let mut at = Raster::default();
        for _ in 0..128 {
            d.tick(&at, mode, &palette, &ram);
            at.advance(mode);
        }
        let line = &d.framebuffer.pixels[..WIDTH];
        assert!(line[..8].iter().all(|&p| p == 7), "first cell: all set");
        assert!(line[8..16].iter().all(|&p| p == 0), "second cell: clear");
        assert_eq!(line.iter().filter(|&&p| p == 7).count(), 40 * 8);
    }

    #[test]
    fn mode_4_pixels_are_two_clocks_wide_and_a_byte_lasts_two_ticks() {
        let mode = DisplayMode::from_bits(4);
        let mut ram = vec![0u8; 0x8000];
        ram[0x5800] = 0b1010_0000;
        let mut d = Display::default();
        d.start_field(0x5800 >> 6, mode);
        let mut at = Raster::default();
        for _ in 0..4 {
            d.tick(&at, mode, &white_on_black(), &ram);
            at.advance(mode);
        }
        let line = &d.framebuffer.pixels[..16];
        assert_eq!(line, [7, 7, 0, 0, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn the_cell_rewinds_at_hsync_except_on_the_last_line_of_a_row() {
        let mode = DisplayMode::from_bits(0);
        let ram = vec![0u8; 0x8000];
        let mut d = Display::default();
        d.start_field(0x3000 >> 6, mode);
        let start = d.cell;
        let mut at = Raster::default();
        let run_line = |d: &mut Display, at: &mut Raster| {
            for _ in 0..128 {
                d.tick(at, mode, &[0xFF; 8], &ram); // all black
                at.advance(mode);
            }
        };
        run_line(&mut d, &mut at);
        assert_eq!(
            d.cell, start,
            "rewound for the next pixel row of the same cells"
        );
        for _ in 0..7 {
            run_line(&mut d, &mut at);
        }
        assert_eq!(
            d.cell,
            start + 80,
            "after the 8th line it carries on to the next row"
        );
        assert_eq!(d.row_addr, (start + 80) >> 3);
    }

    #[test]
    fn blank_lines_draw_nothing_but_the_counters_still_run() {
        let mode = DisplayMode::from_bits(3); // text: rows 8 and 9 of a cell row blank
        let ram = vec![0xFFu8; 0x8000];
        let mut d = Display::default();
        d.start_field(0x4000 >> 6, mode);
        let mut at = Raster::default();
        for _ in 0..10 * 128 {
            d.tick(&at, mode, &white_on_black(), &ram);
            at.advance(mode);
        }
        let lit = |line: usize| {
            d.framebuffer.pixels[line * WIDTH..][..WIDTH]
                .iter()
                .any(|&p| p != 0)
        };
        assert!((0..8).all(lit), "eight picture lines");
        assert!(!lit(8) && !lit(9), "two blank lines");
    }
}
