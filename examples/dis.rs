//! Disassemble part of a ROM: dis FROM TO [ROMFILE]. With no file, the OS ROM
//! (and BASIC at 8000). With a file, that ROM is paged in at 8000 (a 4K ROM
//! is repeated to fill 16K).
use electron_rs::machine::Electron;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hex = |s: &String| u16::from_str_radix(s, 16).unwrap();
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(std::path::Path::new("roms"))
        .unwrap();
    if let Some(file) = args.get(2) {
        let mut rom = std::fs::read(file).unwrap();
        while rom.len() < 0x4000 {
            rom.extend_from_within(..);
        }
        e.bus.memory.load_rom(4, &rom[..0x4000]).unwrap();
        e.bus.ula.write(0xFE05, 4);
    }
    let (mut pc, end) = (hex(&args[0]), hex(&args[1]));
    while pc < end {
        let d = m6502::disasm::disassemble(pc, |x| e.bus.peek(x));
        println!("{pc:04X}  {}", d.text);
        pc += d.length as u16;
    }
}
