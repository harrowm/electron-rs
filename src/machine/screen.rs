//! Reading the text screen back out of RAM.
//!
//! The Electron has no text memory: even in the text modes (3 and 6) the
//! screen is a bitmap that the OS has drawn glyphs into. To find out what is
//! on screen, tests and the debugger decode that bitmap with the same font
//! the OS uses (the 96 glyphs for 32 to 127, at the start of the OS ROM).

use super::electron::Electron;
use super::ula::video::DisplayMode;

const FONT_START: u16 = 0xC000;
const FIRST_GLYPH: u8 = 32;
const GLYPHS: usize = 96;

/// Where a screen address ends up after the ULA's counter overflows 32K: it
/// wraps back to the mode's own start, keeping the low 11 bits.
pub fn wrap_screen_address(addr: u16, mode: DisplayMode) -> u16 {
    if !(0x0800..0x8000).contains(&addr) {
        ((mode.base_address() >> 11) << 11) | (addr & 0x7FF)
    } else {
        addr
    }
}

impl Electron {
    /// The eight rows of pixels of the glyph for `c`, from the OS ROM font.
    fn glyph(&self, c: u8) -> [u8; 8] {
        let base = FONT_START + (c - FIRST_GLYPH) as u16 * 8;
        std::array::from_fn(|i| self.bus.memory.os_byte(base + i as u16))
    }

    /// The text on screen, one string per row, if the display is in a text
    /// mode (3 or 6). Cells that are not a known glyph read as `?`, and a
    /// solid block (the cursor) as a space. Trailing spaces are trimmed.
    pub fn screen_text(&self) -> Option<Vec<String>> {
        let mode = self.bus.ula.mode;
        if !mode.is_text() {
            return None;
        }
        let columns: u16 = if mode.is_40_column() { 40 } else { 80 };
        let start = wrap_screen_address(self.bus.ula.screen_start(), mode);
        let glyphs: Vec<[u8; 8]> = (0..GLYPHS as u8)
            .map(|i| self.glyph(FIRST_GLYPH + i))
            .collect();
        let rows = (0..25u16)
            .map(|row| {
                let line: String = (0..columns)
                    .map(|col| {
                        let cell = start.wrapping_add(row * columns * 8 + col * 8);
                        let bytes: [u8; 8] = std::array::from_fn(|i| {
                            let a = wrap_screen_address(cell.wrapping_add(i as u16), mode);
                            self.bus.memory.ram[a as usize]
                        });
                        if bytes == [0xFF; 8] {
                            ' '
                        } else {
                            glyphs
                                .iter()
                                .position(|g| *g == bytes)
                                .map_or('?', |i| (FIRST_GLYPH + i as u8) as char)
                        }
                    })
                    .collect();
                line.trim_end().to_string()
            })
            .collect();
        Some(rows)
    }

    /// The screen text as one string, blank lines at the end removed.
    pub fn screen_string(&self) -> String {
        let mut rows = self.screen_text().unwrap_or_default();
        while rows.last().is_some_and(|r| r.is_empty()) {
            rows.pop();
        }
        rows.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_addresses_wrap_back_to_the_mode_start() {
        let m6 = DisplayMode::from_bits(6);
        assert_eq!(wrap_screen_address(0x6000, m6), 0x6000);
        assert_eq!(wrap_screen_address(0x7FFF, m6), 0x7FFF);
        assert_eq!(
            wrap_screen_address(0x0010, m6),
            0x6010,
            "past 32K, back to the start"
        );
        assert_eq!(wrap_screen_address(0x8010, m6), 0x6010);
        let m3 = DisplayMode::from_bits(3);
        assert_eq!(wrap_screen_address(0x0123, m3), 0x4123);
        let m0 = DisplayMode::from_bits(0);
        assert_eq!(
            wrap_screen_address(0x0000, m0),
            0x3000,
            "address 0 means the mode's start"
        );
    }
}
