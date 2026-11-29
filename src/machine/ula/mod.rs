//! The Electron's ULA: one chip that does video, sound, tape, keyboard scan,
//! ROM paging and interrupts, and holds the CPU's clock to share RAM.
//!
//! This module grows milestone by milestone; see `plan.md`.

pub mod interrupts;
pub mod video;
