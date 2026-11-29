//! The CPU, the ULA and the bus together, with tiny hand-assembled "OS"
//! ROMs so that every cycle is accounted for.
use electron_rs::machine::Electron;
use electron_rs::machine::memory::ROM_SIZE;

/// An OS ROM image with `code` at C000, the reset vector pointing at it and
/// the IRQ vector at `irq` (or C000).
fn os_with(code: &[u8], irq: Option<(u16, &[u8])>) -> Vec<u8> {
    let mut os = vec![0xEA; ROM_SIZE]; // NOPs
    os[..code.len()].copy_from_slice(code);
    let irq_addr = match irq {
        Some((addr, handler)) => {
            let at = (addr - 0xC000) as usize;
            os[at..at + handler.len()].copy_from_slice(handler);
            addr
        }
        None => 0xC000,
    };
    os[0x3FFC..0x3FFE].copy_from_slice(&0xC000u16.to_le_bytes()); // reset
    os[0x3FFE..0x4000].copy_from_slice(&irq_addr.to_le_bytes()); // irq
    os
}

fn electron_running(os: &[u8]) -> Electron {
    let mut e = Electron::new();
    e.bus.memory.load_os(os).unwrap();
    e.power_on();
    e
}

#[test]
fn code_in_rom_runs_at_2mhz() {
    let mut e = electron_running(&os_with(&[], None));
    let (t0, c0) = (e.bus.ticks, e.cpu.cycles);
    for _ in 0..1000 {
        e.step(); // NOP: 2 cycles, both ROM
    }
    assert_eq!(e.bus.ticks - t0, 2000);
    assert_eq!(e.cpu.cycles - c0, 2000, "one tick per cycle: 2 MHz");
}

#[test]
fn reset_takes_seven_cycles_of_which_the_vector_fetch_is_rom() {
    let e = electron_running(&os_with(&[], None));
    assert_eq!(e.cpu.cycles, 7);
    // Seven cycles: stack pushes (dummy reads, here from page 1 = RAM) and
    // vector reads. The point is just that time passed, and the PC is right.
    assert!(e.bus.ticks >= 7);
    assert_eq!(e.cpu.regs.pc, 0xC000);
}

#[test]
fn code_in_ram_runs_at_about_1mhz() {
    let mut e = electron_running(&os_with(&[], None));
    e.bus.memory.ram[0x2000..0x2800].fill(0xEA); // a sled of NOPs in RAM
    e.cpu.regs.pc = 0x2000;
    let (t0, c0) = (e.bus.ticks, e.cpu.cycles);
    for _ in 0..500 {
        e.step(); // NOP from RAM: both cycles are RAM accesses
    }
    let ticks = e.bus.ticks - t0;
    let cycles = e.cpu.cycles - c0;
    assert_eq!(cycles, 1000);
    // Mode 6 has no screen contention: every RAM cycle is a 1 MHz cycle.
    assert!(
        (2 * cycles - 1..=2 * cycles + 2).contains(&ticks),
        "{ticks} ticks for {cycles} RAM cycles"
    );
}

#[test]
fn the_rtc_interrupt_arrives_fifty_times_a_second() {
    // Reset: SEI; enable RTC (FE00 = 08); CLI; spin.
    let main = [0x78, 0xA9, 0x08, 0x8D, 0x00, 0xFE, 0x58, 0x4C, 0x07, 0xC0];
    // Handler at C100: PHA; LDA #$20; STA $FE05 (clear RTC); INC $70; PLA; RTI
    let handler = [0x48, 0xA9, 0x20, 0x8D, 0x05, 0xFE, 0xE6, 0x70, 0x68, 0x40];
    let mut e = electron_running(&os_with(&main, Some((0xC100, &handler))));
    for _ in 0..100 {
        e.run_frame(); // two seconds
    }
    let count = e.bus.memory.ram[0x70];
    assert!(
        (99..=101).contains(&count),
        "{count} RTC interrupts in 100 frames"
    );
}

#[test]
fn the_display_end_interrupt_arrives_too_and_is_cleared_separately() {
    // Enable both; the handler counts display ends (FE00 bit 2) in $71 and RTCs in $72,
    // clearing whichever it sees.
    let main = [0x78, 0xA9, 0x0C, 0x8D, 0x00, 0xFE, 0x58, 0x4C, 0x07, 0xC0];
    let handler = [
        0x48, // PHA
        0xAD, 0x00, 0xFE, // LDA FE00
        0x48, // PHA
        0x29, 0x04, // AND #4
        0xF0, 0x05, // BEQ skip
        0xE6, 0x71, // INC $71
        0xA9, 0x10, // LDA #$10
        0x8D, 0x05, 0xFE, // STA FE05 -- (at C10E) clear display end
        0x68, // PLA (status)
        0x29, 0x08, // AND #8
        0xF0, 0x05, // BEQ done
        0xE6, 0x72, // INC $72
        0xA9, 0x20, // LDA #$20
        0x8D, 0x05, 0xFE, // STA FE05 clear RTC
        0x68, // PLA
        0x40, // RTI
    ];
    let mut e = electron_running(&os_with(&main, Some((0xC100, &handler))));
    for _ in 0..50 {
        e.run_frame();
    }
    let (display_ends, rtcs) = (e.bus.memory.ram[0x71], e.bus.memory.ram[0x72]);
    assert!(
        (49..=51).contains(&display_ends),
        "{display_ends} display ends"
    );
    assert!((49..=51).contains(&rtcs), "{rtcs} RTCs");
}

#[test]
fn break_keeps_ram_and_power_on_clears_it() {
    let mut e = electron_running(&os_with(&[], None));
    e.bus.memory.ram[0x1234] = 0x99;
    e.bus.ula.write(0xFE00, 0x7C);
    e.reset();
    assert_eq!(e.bus.memory.ram[0x1234], 0x99);
    assert_eq!(e.bus.ula.interrupts.enable(), 0);
    assert_eq!(e.cpu.regs.pc, 0xC000);
    e.power_on();
    assert_eq!(e.bus.memory.ram[0x1234], 0);
    assert_eq!(
        e.bus.ticks,
        e.bus.ticks.min(20),
        "the clock restarts at power-on"
    );
}

#[test]
fn nmi_edge_reaches_the_cpu() {
    // NMI handler at C200 increments $73 and returns; the vector is at FFFA.
    let mut os = os_with(&[0x4C, 0x00, 0xC0], None); // reset: JMP self
    os[0x200..0x205].copy_from_slice(&[0xE6, 0x73, 0x40, 0xEA, 0xEA]);
    os[0x3FFA..0x3FFC].copy_from_slice(&0xC200u16.to_le_bytes());
    let mut e = electron_running(&os);
    for _ in 0..10 {
        e.step();
    }
    assert_eq!(e.bus.memory.ram[0x73], 0);
    e.bus.nmi_edge = true;
    for _ in 0..10 {
        e.step();
    }
    assert_eq!(e.bus.memory.ram[0x73], 1);
}
