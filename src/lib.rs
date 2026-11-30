//! electron-rs: a cycle-accurate Acorn Electron emulator.
//!
//! The CPU is the `m6502` crate. Everything else (the ULA, memory, keyboard,
//! tape, the Plus 1 and Plus 3) is in [`machine`].

pub mod cli;
pub mod machine;
pub mod menu;
pub mod ui;
