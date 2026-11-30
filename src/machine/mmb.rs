//! The MMB container: many single-sided DFS disc images in one file, as the
//! MMFS ROM keeps them on an SD card.
//!
//! The layout (from the MMFS wiki's `MMB-File-Format`, which describes MMB_Utils):
//!
//! ```text
//! offset 0        catalogue: 512 entries of 16 bytes (8,192 bytes)
//!                   entry 0     header: *ONBOOT disc numbers for drives 0-3
//!                               (low bytes, then high bytes)
//!                   entry n+1   disc n: 12 bytes of name, 3 unused, a status byte
//!                               (&00 locked, &0F read/write, &F0 unformatted)
//! offset 8,192    disc 0  (204,800 bytes: 800 sectors of 256)
//!                 disc 1 ...  up to disc 510
//! ```
//!
//! A card made of only the first few discs is shorter than a full MMB (104 MB);
//! the catalogue marks every other slot unformatted, and reads past the end of
//! the data give zeros.

use super::disk::DiskImage;

pub const CATALOGUE_BYTES: usize = 8192;
pub const ENTRY_BYTES: usize = 16;
pub const DISC_BYTES: usize = 204_800;
pub const MAX_DISCS: usize = 511;

pub const LOCKED: u8 = 0x00;
pub const READ_WRITE: u8 = 0x0F;
pub const UNFORMATTED: u8 = 0xF0;

/// The byte offset of disc `n` in the file.
pub fn disc_offset(n: usize) -> usize {
    CATALOGUE_BYTES + n * DISC_BYTES
}

/// An MMB held in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mmb {
    bytes: Vec<u8>,
}

impl Default for Mmb {
    fn default() -> Self {
        Self::new()
    }
}

impl Mmb {
    /// An empty MMB: the catalogue only, every disc unformatted, and the
    /// default `*ONBOOT` discs (0 to 3).
    pub fn new() -> Mmb {
        let mut bytes = vec![0; CATALOGUE_BYTES];
        bytes[..4].copy_from_slice(&[0, 1, 2, 3]);
        for slot in 0..MAX_DISCS {
            bytes[(slot + 1) * ENTRY_BYTES + 15] = UNFORMATTED;
        }
        Mmb { bytes }
    }

    /// Read an MMB from the bytes of a file.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Mmb, String> {
        if bytes.len() < CATALOGUE_BYTES {
            return Err(format!(
                "{} bytes is too short for an MMB (the catalogue alone is {CATALOGUE_BYTES})",
                bytes.len()
            ));
        }
        Ok(Mmb { bytes })
    }

    pub fn to_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Put a disc in slot `n` (0 to 510), with the name the catalogue shows
    /// (12 characters at most) and its status ([`READ_WRITE`] or [`LOCKED`]).
    pub fn set_disc(
        &mut self,
        n: usize,
        name: &str,
        image: &DiskImage,
        status: u8,
    ) -> Result<(), String> {
        if n >= MAX_DISCS {
            return Err(format!(
                "disc {n} is beyond the last slot ({})",
                MAX_DISCS - 1
            ));
        }
        let data = image.to_bytes();
        if data.len() != DISC_BYTES {
            return Err(format!(
                "an MMB holds single-sided 80-track discs of {DISC_BYTES} bytes, not {}",
                data.len()
            ));
        }
        let end = disc_offset(n) + DISC_BYTES;
        if self.bytes.len() < end {
            self.bytes.resize(end, 0);
        }
        self.bytes[disc_offset(n)..end].copy_from_slice(data);
        let entry = (n + 1) * ENTRY_BYTES;
        self.bytes[entry..entry + 12].fill(0);
        for (slot, c) in self.bytes[entry..entry + 12].iter_mut().zip(name.chars()) {
            *slot = c as u8;
        }
        self.bytes[entry + 15] = status;
        Ok(())
    }

    /// The status byte of slot `n`.
    pub fn status(&self, n: usize) -> u8 {
        self.bytes
            .get((n + 1) * ENTRY_BYTES + 15)
            .copied()
            .unwrap_or(UNFORMATTED)
    }

    /// The name in slot `n`'s catalogue entry (empty if it has none).
    pub fn name(&self, n: usize) -> String {
        let at = (n + 1) * ENTRY_BYTES;
        self.bytes
            .get(at..at + 12)
            .map(|b| {
                b.iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| c as char)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .unwrap_or_default()
    }

    /// The disc in slot `n`, if the slot is formatted and the data is there.
    pub fn disc(&self, n: usize) -> Option<DiskImage> {
        if n >= MAX_DISCS || self.status(n) == UNFORMATTED {
            return None;
        }
        let data = self
            .bytes
            .get(disc_offset(n)..disc_offset(n) + DISC_BYTES)?;
        DiskImage::from_bytes(data.to_vec(), 1).ok()
    }

    /// The `*ONBOOT` disc number for drive `drive` (0 to 3).
    pub fn onboot(&self, drive: usize) -> usize {
        self.bytes[drive] as usize + 256 * self.bytes[4 + drive] as usize
    }

    /// Set the `*ONBOOT` disc for a drive.
    pub fn set_onboot(&mut self, drive: usize, disc: usize) {
        self.bytes[drive] = disc as u8;
        self.bytes[4 + drive] = (disc >> 8) as u8;
    }

    /// How many slots hold a formatted disc.
    pub fn formatted_discs(&self) -> usize {
        (0..MAX_DISCS)
            .filter(|&n| self.status(n) != UNFORMATTED)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc_with(name: &str) -> DiskImage {
        let mut d = DiskImage::blank_80_track(1);
        d.set_title(name);
        d.add_file("HELLO", 0x1900, 0x1900, b"hi").unwrap();
        d
    }

    #[test]
    fn a_new_mmb_has_only_a_catalogue_with_every_slot_unformatted() {
        let m = Mmb::new();
        assert_eq!(m.to_bytes().len(), 8192);
        assert_eq!(m.formatted_discs(), 0);
        assert_eq!(m.status(0), UNFORMATTED);
        assert_eq!(m.status(510), UNFORMATTED);
        assert_eq!(m.status(511), UNFORMATTED, "past the end");
        assert_eq!(
            (0..4).map(|d| m.onboot(d)).collect::<Vec<_>>(),
            [0, 1, 2, 3],
            "the default *ONBOOT discs"
        );
        assert!(m.disc(0).is_none());
    }

    #[test]
    fn discs_go_where_the_format_puts_them() {
        let mut m = Mmb::new();
        m.set_disc(0, "FIRST", &disc_with("FIRST"), READ_WRITE)
            .unwrap();
        m.set_disc(2, "THIRD", &disc_with("THIRD"), LOCKED).unwrap();
        assert_eq!(disc_offset(0), 8192);
        assert_eq!(disc_offset(1), 212_992, "from the format's own table");
        assert_eq!(disc_offset(510), 8192 + 510 * 204_800);
        assert_eq!(
            m.to_bytes().len(),
            disc_offset(3),
            "as long as the last disc needs"
        );
        assert_eq!((m.name(0).as_str(), m.status(0)), ("FIRST", 0x0F));
        assert_eq!((m.name(2).as_str(), m.status(2)), ("THIRD", 0x00));
        assert_eq!(m.status(1), UNFORMATTED, "the gap is not a disc");
        assert_eq!(m.formatted_discs(), 2);
        let back = m.disc(2).unwrap();
        assert_eq!(back.catalogue()[0].name, "HELLO");
        assert!(m.disc(1).is_none());
        // The entry for disc 0 is entry 1, at byte 16.
        assert_eq!(&m.to_bytes()[16..21], b"FIRST");
        assert_eq!(m.to_bytes()[16 + 15], 0x0F);
    }

    #[test]
    fn onboot_numbers_are_split_into_low_and_high_bytes() {
        let mut m = Mmb::new();
        m.set_onboot(3, 500);
        assert_eq!(m.to_bytes()[3], 0xF4, "the wiki's *ONBOOT 3 500 example");
        assert_eq!(m.to_bytes()[7], 0x01);
        assert_eq!(m.onboot(3), 500);
    }

    #[test]
    fn bad_discs_and_slots_are_refused() {
        let mut m = Mmb::new();
        assert!(m.set_disc(511, "X", &disc_with("X"), READ_WRITE).is_err());
        assert!(
            m.set_disc(0, "X", &DiskImage::blank(1, 40), READ_WRITE)
                .is_err()
        );
        assert!(m.disc(511).is_none());
    }

    #[test]
    fn long_names_are_cut_and_the_whole_file_round_trips() {
        let mut m = Mmb::new();
        m.set_disc(0, "A VERY LONG DISC NAME", &disc_with("X"), READ_WRITE)
            .unwrap();
        assert_eq!(
            m.name(0),
            "A VERY LONG",
            "twelve characters, trailing space trimmed"
        );
        let again = Mmb::from_bytes(m.to_bytes().to_vec()).unwrap();
        assert_eq!(again, m);
        assert!(Mmb::from_bytes(vec![0; 100]).is_err());
    }
}
