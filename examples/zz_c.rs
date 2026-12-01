use electron_rs::machine::{
    mmb::{Mmb, READ_WRITE},
    tape::TapeImage,
};
use electron_rs::menu::{build, convert, source, verify};
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entries = source::read_uefs(Path::new("/tmp/tosec/games_uef.zip")).unwrap();
    let e = entries.iter().find(|e| e.path.contains(&a[1])).unwrap();
    let tape = TapeImage::from_uef(&e.bytes).unwrap();
    let conv = convert::convert(&tape.files());
    let t = verify::run_tape(Path::new("roms"), tape).unwrap();
    let disc = build::title_disc(&conv, '$').unwrap();
    let d = verify::run_card(
        Path::new("roms"),
        disc,
        &conv.start.as_ref().unwrap().command(),
    )
    .unwrap();
    println!(
        "## tape {:?}  card {:?}",
        t.outcome.word(),
        d.outcome.word()
    );
    let (tr, dr) = (&t.ram, &d.ram); // from &E00
    let mut regions: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < tr.len().min(dr.len()) {
        if tr[i] != dr[i] {
            let s = i;
            while i < tr.len().min(dr.len()) && tr[i] != dr[i] {
                i += 1;
            }
            regions.push((s + 0xE00, i - s));
        } else {
            i += 1;
        }
    }
    println!("## {} differing regions; first 25:", regions.len());
    for (s, n) in regions.iter().take(25) {
        println!(
            "## &{:04X} len {}  tape {:02X?} card {:02X?}",
            s,
            n,
            &tr[s - 0xE00..s - 0xE00 + (*n).min(6)],
            &dr[s - 0xE00..s - 0xE00 + (*n).min(6)]
        );
    }
}
