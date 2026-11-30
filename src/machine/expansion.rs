//! The Plus 1 and Plus 3 expansions, on the 1 MHz bus (the FRED page, `FC00`).
//!
//! **Plus 1** (`FC70-FC72`): two analogue joystick channels pairs through an
//! analogue-to-digital converter, a Centronics printer port, and two cartridge
//! slots (sideways ROMs 0 to 3). Its 4K ROM sits in ROM slot 12 and provides
//! the operating system calls (`OSBYTE 128`, the printer driver).
//!
//! **Plus 3** (`FCC0-FCC7`): a WD1770 floppy disk controller with two drives
//! and its own ROM, the Advanced Disc Filing System. Its interrupt and data
//! request lines are wired to the CPU's NMI, so a disk transfer interrupts the
//! CPU once for every byte.
//!
//! The registers follow Elkulator's `mem.c` and `adc.c` (the only complete
//! description there is); the converter is the simple 8-bit one it uses.

use serde::{Deserialize, Serialize};

use super::disk::DiskImage;
use super::fdc1770::{
    CONTROL_REGISTER, DATA_REGISTER, Fdc1770, SECTOR_REGISTER, STATUS_REGISTER, TRACK_REGISTER,
    control,
};

/// ROM slots the expansions' ROMs go in.
pub const PLUS1_ROM_SLOT: u8 = 12;
/// The ADFS ROM can be anywhere (15 is the highest priority, so it is the
/// default filing system), but the DFS ROM pages itself in with a fixed
/// `FE05 = 83` (found by disassembling it), so it must be in slot 3, which is
/// also one of the cartridge slots' ROM numbers. Elkulator does the same.
pub const ADFS_ROM_SLOT: u8 = 15;
pub const DFS_ROM_SLOT: u8 = 3;
/// Where ADFS goes when the machine is to start in DFS: below the DFS ROM.
pub const ADFS_LOW_ROM_SLOT: u8 = 2;

/// Ticks (2 MHz cycles) an analogue conversion takes.
const CONVERSION_TICKS: u32 = 80;

/// One analogue joystick: both axes from -128 to 127 and a fire button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stick {
    pub x: i16,
    pub y: i16,
    pub fire: bool,
}

impl Stick {
    fn axis(&self, axis: usize) -> i16 {
        if axis == 0 { self.x } else { self.y }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plus1 {
    pub sticks: [Stick; 2],
    adc_data: u8,
    status: u8,
    converting: u32,
    /// Everything the Electron has sent to the printer port.
    pub printer: Vec<u8>,
}

impl Default for Plus1 {
    fn default() -> Self {
        Plus1 {
            sticks: [Stick::default(); 2],
            adc_data: 0,
            status: 0x7F,
            converting: 0,
            printer: Vec::new(),
        }
    }
}

impl Plus1 {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a conversion. The low two bits of `value` choose the channel
    /// (0 and 1: the first stick's X and Y; 2 and 3: the second's); bits 2
    /// and 3 choose what is taken from it (Elkulator's reading of the
    /// converter: the result is the difference of two axes, centred on 128).
    fn start_conversion(&mut self, value: u8) {
        let channel = (value & 3) as usize;
        let (stick, axis) = (channel / 2, channel % 2);
        let first = -(self.sticks[stick].axis(axis) as i32);
        let second = match value & 0xC {
            0 | 8 => -(self.sticks[stick].axis(1 - axis) as i32),
            4 => 0,
            _ => -(self.sticks[1].y as i32),
        };
        let first = first.clamp(-128, 127);
        let second = second.clamp(-128, 127);
        self.adc_data = (first - second + 128) as u8;
        self.status |= 0x40;
        self.converting = CONVERSION_TICKS;
    }

    /// A read, which changes nothing here (so also fine for the debugger).
    pub fn peek(&self, addr: u16) -> Option<u8> {
        match addr {
            0xFC70 => Some(self.adc_data),
            0xFC72 => {
                // Bits 4 and 5: the fire buttons, low when pressed. Bit 6:
                // converting. Bit 7: printer busy (never).
                let mut status = self.status | 0x30;
                for (i, stick) in self.sticks.iter().enumerate() {
                    if stick.fire {
                        status &= !(0x10 << i);
                    }
                }
                Some(status)
            }
            _ => None,
        }
    }

    pub fn read(&mut self, addr: u16) -> Option<u8> {
        self.peek(addr)
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0xFC70 => self.start_conversion(value),
            0xFC71 => self.printer.push(value),
            _ => {}
        }
    }

    /// One tick: a conversion in progress finishes in time.
    pub fn tick(&mut self) {
        if self.converting > 0 {
            self.converting -= 1;
            if self.converting == 0 {
                self.status &= !0x40;
            }
        }
    }

    pub fn take_printer_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.printer)
    }
}

/// Plus 3 control register `FCC0` bits.
mod plus3_control {
    pub const DRIVE_1: u8 = 0x02;
    pub const SIDE: u8 = 0x04;
    pub const SINGLE_DENSITY: u8 = 0x08;
}

#[derive(Default)]
pub struct Plus3 {
    pub fdc: Fdc1770,
    pub drives: [Option<DiskImage>; 2],
    control: u8,
    nmi_was_asserted: bool,
}

impl Plus3 {
    pub fn new() -> Self {
        Self::default()
    }

    /// The BREAK key: the controller resets (the disks stay in).
    pub fn reset(&mut self) {
        self.fdc.reset();
        self.nmi_was_asserted = false;
    }

    pub fn read(&mut self, addr: u16) -> Option<u8> {
        let register = match addr {
            0xFCC4 => STATUS_REGISTER,
            0xFCC5 => TRACK_REGISTER,
            0xFCC6 => SECTOR_REGISTER,
            0xFCC7 => DATA_REGISTER,
            // The rest of the block answers `FE`, not open bus: the ADFS ROM
            // reads `FCC0` at start-up and gives up unless its low two bits
            // are not both clear (an open bus would read `FC`).
            0xFCC0..=0xFCC3 => return Some(0xFE),
            _ => return None,
        };
        Some(self.fdc.read(register))
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        let register = match addr {
            0xFCC0 => {
                self.control = value;
                self.fdc
                    .write(CONTROL_REGISTER, translate_control(value), &mut self.drives);
                return;
            }
            0xFCC4 => STATUS_REGISTER,
            0xFCC5 => TRACK_REGISTER,
            0xFCC6 => SECTOR_REGISTER,
            0xFCC7 => DATA_REGISTER,
            _ => return,
        };
        self.fdc.write(register, value, &mut self.drives);
    }

    /// The NMI line: the controller's interrupt or data request.
    fn nmi_line(&self) -> bool {
        self.fdc.data_request()
    }

    /// Advance the controller by one of its (1 MHz) cycles. Returns true if
    /// the NMI line has just gone low (a falling edge: the CPU takes it).
    pub fn tick(&mut self) -> bool {
        self.fdc.tick(&mut self.drives);
        let now = self.nmi_line();
        let edge = now && !self.nmi_was_asserted;
        self.nmi_was_asserted = now;
        edge
    }

    pub fn control(&self) -> u8 {
        self.control
    }

    /// Put the control register back as it was (after loading a save state).
    pub fn restore_control(&mut self, value: u8) {
        self.write(0xFCC0, value);
    }
}

/// The Plus 3's control register as the chip model's control bits: the
/// Plus 3 selects drive 1 with a set bit, the side with bit 2, single
/// density with bit 3, and has no reset bit (the chip is never held in reset).
fn translate_control(value: u8) -> u8 {
    let mut chip = control::NOT_RESET;
    if value & plus3_control::DRIVE_1 == 0 {
        chip |= control::DRIVE_0;
    }
    if value & plus3_control::SIDE != 0 {
        chip |= control::SIDE;
    }
    if value & plus3_control::SINGLE_DENSITY != 0 {
        chip |= control::SINGLE_DENSITY;
    }
    chip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adc_reads_back_the_stick_centred_on_128() {
        let mut p = Plus1::new();
        // Centre: channel 0, 0 - 0 + 128.
        p.write(0xFC70, 0x00);
        assert_eq!(p.read(0xFC70), Some(128));
        // X to the extremes. The converter inverts the axis: -pos.
        p.sticks[0].x = 127;
        p.write(0xFC70, 0x04); // bits 2-3 = 1: no second term
        assert_eq!(p.read(0xFC70), Some((-127 + 128) as u8));
        p.sticks[0].x = -128;
        p.write(0xFC70, 0x04);
        assert_eq!(
            p.read(0xFC70),
            Some(255),
            "-(-128) clamps to 127: 127 + 128"
        );
    }

    #[test]
    fn channels_select_the_stick_and_axis() {
        let mut p = Plus1::new();
        p.sticks[0] = Stick {
            x: 10,
            y: 20,
            fire: false,
        };
        p.sticks[1] = Stick {
            x: 30,
            y: 40,
            fire: false,
        };
        let mut value = |channel: u8| {
            p.write(0xFC70, 0x04 | channel);
            p.read(0xFC70).unwrap() as i32 - 128
        };
        assert_eq!(value(0), -10);
        assert_eq!(value(1), -20);
        assert_eq!(value(2), -30);
        assert_eq!(value(3), -40);
    }

    #[test]
    fn bits_2_and_3_choose_the_second_term() {
        let mut p = Plus1::new();
        p.sticks[0] = Stick {
            x: 10,
            y: 20,
            fire: false,
        };
        p.sticks[1] = Stick {
            x: 0,
            y: 7,
            fire: false,
        };
        // 0 and 8: minus the other axis of the same stick: (-10) - (-20).
        for bits in [0x00, 0x08] {
            p.write(0xFC70, bits);
            assert_eq!(p.read(0xFC70), Some((-10 + 20 + 128) as u8));
        }
        // 12: minus the second stick's Y.
        p.write(0xFC70, 0x0C);
        assert_eq!(p.read(0xFC70), Some((-10 + 7 + 128) as u8));
    }

    #[test]
    fn status_shows_the_fire_buttons_low_and_the_converter_busy_for_a_while() {
        let mut p = Plus1::new();
        assert_eq!(p.read(0xFC72).unwrap() & 0x30, 0x30, "no buttons");
        p.sticks[0].fire = true;
        assert_eq!(p.read(0xFC72).unwrap() & 0x30, 0x20);
        p.sticks[1].fire = true;
        assert_eq!(p.read(0xFC72).unwrap() & 0x30, 0x00);
        p.sticks = [Stick::default(); 2];
        // Busy bit: set by a conversion, clear 80 ticks later.
        p.write(0xFC70, 0);
        assert_ne!(p.read(0xFC72).unwrap() & 0x40, 0);
        for _ in 0..79 {
            p.tick();
        }
        assert_ne!(p.read(0xFC72).unwrap() & 0x40, 0, "still converting");
        p.tick();
        assert_eq!(p.read(0xFC72).unwrap() & 0x40, 0, "done");
        assert_eq!(
            p.read(0xFC72).unwrap() & 0x80,
            0,
            "the printer is never busy"
        );
    }

    #[test]
    fn the_printer_port_collects_bytes() {
        let mut p = Plus1::new();
        for b in b"Hello" {
            p.write(0xFC71, *b);
        }
        assert_eq!(p.take_printer_output(), b"Hello");
        assert!(p.take_printer_output().is_empty());
    }

    #[test]
    fn other_addresses_are_not_the_plus_1s() {
        let mut p = Plus1::new();
        assert_eq!(p.read(0xFC71), None);
        assert_eq!(p.read(0xFC00), None);
        p.write(0xFC00, 5); // ignored
    }

    #[test]
    fn plus_3_control_register_translates_to_the_chips_bits() {
        use control::*;
        assert_eq!(translate_control(0x00), NOT_RESET | DRIVE_0);
        assert_eq!(translate_control(0x02), NOT_RESET, "drive 1");
        assert_eq!(translate_control(0x04), NOT_RESET | DRIVE_0 | SIDE);
        assert_eq!(
            translate_control(0x08),
            NOT_RESET | DRIVE_0 | SINGLE_DENSITY
        );
    }

    fn disk_with_marked_sector() -> DiskImage {
        let mut data = vec![0u8; 80 * 16 * 256];
        data[5 * 16 * 256 + 3 * 256] = 0x5A; // track 5, sector 3, byte 0
        DiskImage::from_adfs_bytes(data).unwrap()
    }

    /// Run the controller until `done`, taking NMI edges.
    fn run(p: &mut Plus3, cycles: u32) -> u32 {
        (0..cycles).filter(|_| p.tick()).count() as u32
    }

    #[test]
    fn registers_are_at_fcc4_to_fcc7_and_nowhere_else() {
        let mut p = Plus3::new();
        p.write(0xFCC5, 12); // track
        p.write(0xFCC6, 4); // sector
        assert_eq!(p.read(0xFCC5), Some(12));
        assert_eq!(p.read(0xFCC6), Some(4));
        assert!(p.read(0xFCC4).is_some());
        assert_eq!(
            p.read(0xFCC0),
            Some(0xFE),
            "the control register reads as FE"
        );
        assert_eq!(p.read(0xFCC3), Some(0xFE));
        assert_eq!(p.read(0xFCC8), None);
        p.write(0xFCC8, 1);
    }

    #[test]
    fn reading_a_sector_interrupts_once_per_byte_through_the_nmi() {
        let mut p = Plus3::new();
        p.drives[0] = Some(disk_with_marked_sector());
        p.write(0xFCC0, 0x00); // drive 0, side 0, double density
        p.write(0xFCC4, 0x03); // restore
        run(&mut p, 20_000);
        p.write(0xFCC7, 5); // the data register holds the track to seek to
        p.write(0xFCC4, 0x10); // seek to track 5
        run(&mut p, 50_000);
        assert_eq!(p.read(0xFCC5), Some(5), "the head arrived");
        p.write(0xFCC6, 3);
        p.write(0xFCC4, 0x80); // read sector
        let mut bytes = Vec::new();
        let mut edges = 0;
        for _ in 0..200_000 {
            if p.tick() {
                edges += 1;
            }
            if p.fdc.data_request() && bytes.len() < 256 {
                bytes.push(p.read(0xFCC7).unwrap());
            }
        }
        assert_eq!(bytes.len(), 256);
        assert_eq!(bytes[0], 0x5A, "the sector's first byte");
        assert!(edges >= 256, "{edges} NMI edges for 256 bytes");
    }

    #[test]
    fn a_ticking_controller_with_nothing_to_do_never_interrupts() {
        let mut p = Plus3::new();
        assert_eq!(run(&mut p, 100_000), 0);
        p.reset();
        assert_eq!(run(&mut p, 100), 0);
    }

    #[test]
    fn the_control_register_is_remembered() {
        let mut p = Plus3::new();
        p.write(0xFCC0, 0x0E);
        assert_eq!(p.control(), 0x0E);
    }

    #[test]
    fn disk_images_have_the_right_geometry() {
        let d = disk_with_marked_sector();
        assert_eq!((d.sides, d.tracks, d.sectors_per_track), (1, 80, 16));
        assert_eq!(d.read_sector(5, 0, 3).unwrap()[0], 0x5A);
        assert!(
            d.read_sector(5, 0, 16).is_none(),
            "ADFS has 16 sectors a track"
        );
        assert!(d.read_sector(80, 0, 0).is_none());
        // Two sides are one after the other.
        let mut data = vec![0u8; 2 * 80 * 16 * 256];
        data[80 * 16 * 256] = 0x77; // side 1, track 0, sector 0
        let d = DiskImage::from_adfs_bytes(data).unwrap();
        assert_eq!((d.sides, d.tracks), (2, 80));
        assert_eq!(d.read_sector(0, 1, 0).unwrap()[0], 0x77);
        assert!(DiskImage::from_adfs_bytes(vec![0; 1000]).is_err());
    }

    #[test]
    fn files_are_recognised_by_their_extension() {
        let adfs = vec![0u8; 40 * 16 * 256];
        assert_eq!(
            DiskImage::from_file("x.ADF", adfs.clone())
                .unwrap()
                .sectors_per_track,
            16
        );
        assert_eq!(
            DiskImage::from_file("x.adl", adfs)
                .unwrap()
                .sectors_per_track,
            16
        );
        let dfs = vec![0u8; 40 * 10 * 256];
        assert_eq!(DiskImage::from_file("x.ssd", dfs.clone()).unwrap().sides, 1);
        assert_eq!(DiskImage::from_file("x.dsd", dfs).unwrap().sides, 2);
        assert!(
            DiskImage::from_file("x.txt", vec![0; 4096])
                .unwrap_err()
                .contains(".txt")
        );
    }
}

#[cfg(test)]
mod single_density {
    use super::*;

    #[test]
    fn a_seek_completes_in_single_density_with_the_control_value_the_dfs_writes() {
        let mut p = Plus3::new();
        p.drives[0] = Some(DiskImage::blank_80_track(1));
        p.write(0xFCC0, 0x29);
        p.write(0xFCC5, 0);
        p.write(0xFCC7, 0);
        p.write(0xFCC4, 0x10);
        for _ in 0..200_000 {
            p.tick();
        }
        let status = p.read(0xFCC4).unwrap();
        assert_eq!(status & 1, 0, "the seek finished, status {status:02X}");
    }
}
