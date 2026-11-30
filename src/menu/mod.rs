//! The menu builder: turns a collection of Electron tape images into a series
//! of disc images with a menu program on each, and a JSON catalogue recording
//! what is known about every title (see `plan_menu.md`).
//!
//! The pieces, in the order the data flows:
//!
//! * [`source`]: get the archive (download it once, read its zip);
//! * [`tosec`]: read a title, year, publisher and flags from a TOSEC file name
//!   and choose the best version of each title;
//! * [`convert`]: take the files off a tape image and decide how the title is
//!   started from a disc;
//! * [`catalogue`]: the JSON database, so nothing is fetched or worked out twice;
//! * [`build`]: lay the titles out on discs, write the menu program, make the
//!   `.ssd` files;
//! * [`verify`]: start every title on the real emulator and record what happened.

pub mod archive;
pub mod build;
pub mod catalogue;
pub mod cli;
pub mod convert;
pub mod loader;
pub mod source;
pub mod tosec;
pub mod verify;
