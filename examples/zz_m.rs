use electron_rs::machine::keyboard::{find_key, key_for_char};
use electron_rs::machine::{
    Electron,
    disk::DiskImage,
    mmb::{Mmb, READ_WRITE},
    sdcard::SdCard,
    tape::TapeImage,
};
use electron_rs::menu::verify::Rig;
use electron_rs::menu::{build, convert, source};
use std::path::Path;

/// zz_m TITLE [BRK | line ...]: boot the title from a card, then either type lines
/// and print the replies, or (BRK) report the first BRK executed from RAM.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entries = source::read_uefs(Path::new("/tmp/tosec/games_uef.zip")).unwrap();
    let e = entries.iter().find(|e| e.path.contains(&a[1])).unwrap();
    let tape = TapeImage::from_uef(&e.bytes).unwrap();
    let conv = convert::convert(&tape.files());
    let disc: DiskImage = build::title_disc(&conv, '$').unwrap();
    let mut mmb = Mmb::new();
    mmb.set_disc(1, "T", &disc, READ_WRITE).unwrap();
    let mut m = Electron::new();
    m.bus.memory.load_standard_roms(Path::new("roms")).unwrap();
    m.fit_card(
        Path::new("roms"),
        SdCard::from_bytes(mmb.to_bytes().to_vec()),
    )
    .unwrap();
    m.power_on();
    let mut r = Rig::new(m);
    r.frames(600);
    r.type_line("*DIN 0 1");
    r.frames(300);
    r.e.bus.select_title(1, '$');
    let start = conv.start.as_ref().unwrap().command();
    if a.get(2).map(|x| x.as_str()) == Some("BRK") {
        for c in start.chars() {
            if let Some((k, sh)) = key_for_char(c) {
                r.tap(k, sh);
            }
        }
        let ret = find_key("RETURN").unwrap();
        r.e.bus.keyboard.set_key(ret, true);
        let mut hist: std::collections::VecDeque<u16> = Default::default();
        let mut n = 0;
        for i in 0..120_000_000u64 {
            if i == 300_000 {
                r.e.bus.keyboard.set_key(ret, false);
            }
            let pc = r.e.cpu.regs.pc;
            hist.push_back(pc);
            if hist.len() > 140 {
                hist.pop_front();
            }
            if r.e.bus.peek(pc) == 0 && pc < 0x8000 && n < 3 && i > 1_000_000 {
                println!("## BRK at &{pc:04X} step {i}; recent pcs {:04X?}", hist);
                println!(
                    "## sp={:02X} stack {:02X?}",
                    r.e.cpu.regs.sp,
                    (0x1E0u16..0x200)
                        .map(|x| r.e.bus.peek(x))
                        .collect::<Vec<_>>()
                );
                let bytes: Vec<u8> = (pc.saturating_sub(10)..pc + 4)
                    .map(|x| r.e.bus.peek(x))
                    .collect();
                println!("## bytes {:02X?}", bytes);
                n += 1;
            }
            r.e.step();
        }
        return;
    }
    r.type_line(&start);
    r.frames(2500);
    for l in &a[2..] {
        r.clear();
        r.type_line(l);
        r.frames(300);
        println!("## {l} -> {}", r.printed);
    }
}
