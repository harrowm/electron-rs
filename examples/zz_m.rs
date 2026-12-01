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
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entries = source::read_uefs(Path::new("/tmp/tosec/games_uef.zip")).unwrap();
    let e = entries.iter().find(|e| e.path.contains(&a[1])).unwrap();
    let tape = TapeImage::from_uef(&e.bytes).unwrap();
    let conv = convert::convert(&tape.files());
    let disc = build::title_disc(&conv, '$').unwrap();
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
    r.type_line(&conv.start.as_ref().unwrap().command());
    r.frames(2500);
    for l in &a[2..] {
        r.clear();
        r.type_line(l);
        r.frames(300);
        println!("## {l} -> {}", r.printed);
    }
}
