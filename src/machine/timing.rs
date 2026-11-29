//! How long each CPU access takes: the ULA stretching the CPU's clock.
//!
//! The unit of time is the **tick**: one cycle of the 2 MHz clock (500 ns),
//! eight pixels of the ULA's 16 MHz pixel clock. The CPU does not run at a
//! fixed speed on the Electron. The ULA decides, access by access, how long
//! the CPU's clock is held (the rules below come from the `clk_gen1` process
//! of hoglet67's ElectronULA.vhd, which was checked against real machines, and
//! agree with the Advanced User Guide and Elkulator's `waitforramsync`):
//!
//! * **ROM** (the OS, and sideways ROMs): a full 2 MHz cycle, one tick, never
//!   delayed.
//! * **RAM** and **I/O**: only reachable on the 1 MHz clock. A cycle that
//!   starts on a 1 MHz boundary (an even tick) lasts two ticks. One that
//!   starts half way through (an odd tick) has to wait for the next boundary
//!   first, so it lasts three. This is "a 2 MHz cycle lost half the time".
//! * **RAM while the ULA is drawing in modes 0 to 3** (80 bytes per line): the
//!   ULA needs every RAM slot, so the CPU is held until the display window of
//!   the line is over. Modes 4 to 6 (40 bytes per line) leave a free slot and
//!   need nothing extra.

/// Ticks (2 MHz cycles) in one scanline: 64 microseconds.
pub const TICKS_PER_LINE: u32 = 128;

/// What the CPU is accessing, as far as timing goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessKind {
    /// The OS ROM and paged ROMs (and sideways RAM): 2 MHz, never held.
    Rom,
    /// Main RAM (`0000-7FFF`): 1 MHz, and held while the ULA reads the screen.
    Ram,
    /// `FC00-FEFF` and the keyboard (paged ROM 8 and 9): 1 MHz, never held.
    Io,
}

/// How many ticks an access takes.
///
/// `start_tick` is the machine's tick count when the CPU cycle starts; only
/// its parity (the 1 MHz phase) matters, plus what `contended` says.
/// `contended(tick)` says whether the ULA is using every RAM slot at that
/// tick (see [`crate::machine::ula::video::Raster::contended_after`]); it is
/// only asked about odd ticks, because the ULA looks once per 1 MHz cycle.
pub fn access_cost(
    kind: AccessKind,
    start_tick: u64,
    mut contended: impl FnMut(u64) -> bool,
) -> u32 {
    if kind == AccessKind::Rom {
        return 1;
    }
    // The 1 MHz cycle that ends this access is checked in its second tick:
    // the one after the start if we start on a boundary, two after if not.
    let mut check = if start_tick.is_multiple_of(2) {
        start_tick + 1
    } else {
        start_tick + 2
    };
    if kind == AccessKind::Ram {
        while contended(check) {
            check += 2;
        }
    }
    (check + 1 - start_tick) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEVER: fn(u64) -> bool = |_| false;

    #[test]
    fn rom_is_one_tick_whatever_the_phase() {
        for start in 0..4 {
            assert_eq!(access_cost(AccessKind::Rom, start, NEVER), 1);
            assert_eq!(access_cost(AccessKind::Rom, start, |_| true), 1);
        }
    }

    #[test]
    fn ram_and_io_take_two_ticks_on_a_1mhz_boundary_and_three_off_it() {
        for kind in [AccessKind::Ram, AccessKind::Io] {
            assert_eq!(access_cost(kind, 10, NEVER), 2);
            assert_eq!(access_cost(kind, 11, NEVER), 3);
        }
    }

    #[test]
    fn a_stream_of_ram_accesses_runs_at_1mhz() {
        // After the first, every access starts on a boundary and takes two.
        let mut tick = 7u64; // start off the boundary
        let mut total = 0;
        for _ in 0..100 {
            let cost = access_cost(AccessKind::Ram, tick, NEVER);
            tick += cost as u64;
            total += cost;
        }
        assert_eq!(total, 3 + 99 * 2);
    }

    #[test]
    fn rom_then_ram_alternation_shows_the_lost_cycle() {
        // ROM (1) from an even tick leaves us odd, so the RAM access costs 3.
        let mut tick = 0u64;
        tick += access_cost(AccessKind::Rom, tick, NEVER) as u64;
        assert_eq!(tick % 2, 1);
        assert_eq!(access_cost(AccessKind::Ram, tick, NEVER), 3);
    }

    #[test]
    fn io_is_never_held_by_the_display() {
        assert_eq!(access_cost(AccessKind::Io, 0, |_| true), 2);
    }

    /// A display window of ticks 0..80 of each 128-tick line.
    fn window(tick: u64) -> bool {
        tick % 128 < 80
    }

    #[test]
    fn ram_is_held_until_the_display_window_ends() {
        // Starting at the first tick of the line: held until tick 82.
        assert_eq!(access_cost(AccessKind::Ram, 0, window), 82);
        // Starting at tick 78: the checks at 79 fail, 81 passes: ends at 82.
        assert_eq!(access_cost(AccessKind::Ram, 78, window), 4);
        // Starting at 79 (odd): the check is at 81, which passes.
        assert_eq!(access_cost(AccessKind::Ram, 79, window), 3);
        // Starting at 80 and 81: the window is already over.
        assert_eq!(access_cost(AccessKind::Ram, 80, window), 2);
        assert_eq!(access_cost(AccessKind::Ram, 81, window), 3);
        // Outside the window nothing is added.
        assert_eq!(access_cost(AccessKind::Ram, 100, window), 2);
    }

    #[test]
    fn an_access_started_late_in_the_line_can_be_held_by_the_next_line() {
        // Start at tick 127 (odd): the check is at tick 129 = tick 1 of the
        // next line, inside its window, so it is held until tick 82 there.
        let cost = access_cost(AccessKind::Ram, 127, window);
        assert_eq!(127 + cost as u64, 128 + 82);
    }
}
