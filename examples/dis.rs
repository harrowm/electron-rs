//! Disassemble part of the OS ROM: dis FROM TO
use electron_rs::machine::Electron;
fn main() {
    let a: Vec<u16> = std::env::args()
        .skip(1)
        .map(|s| u16::from_str_radix(&s, 16).unwrap())
        .collect();
    let mut e = Electron::new();
    e.bus
        .memory
        .load_standard_roms(std::path::Path::new("roms"))
        .unwrap();
    let mut pc = a[0];
    while pc < a[1] {
        let d = m6502::disasm::disassemble(pc, |x| e.bus.peek(x));
        println!("{pc:04X}  {}", d.text);
        pc += d.length as u16;
    }
}
