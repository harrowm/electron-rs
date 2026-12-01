use electron_rs::machine::tape::TapeImage;
use electron_rs::menu::{convert, source};
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entries = source::read_uefs(Path::new("/tmp/tosec/games_uef.zip")).unwrap();
    let e = entries.iter().find(|e| e.path.contains(&a[1])).unwrap();
    let tape = TapeImage::from_uef(&e.bytes).unwrap();
    for f in convert::convert(&tape.files()).files {
        let _ = std::fs::write(format!("/tmp/menu-run/f_{}.bin", f.name), &f.data);
        let n = f.data.len().min(48);
        println!(
            "{} load={:X} exec={:X} len={} first: {:02X?} last: {:02X?}",
            f.name,
            f.load_address,
            f.exec_address,
            f.data.len(),
            &f.data[..n.min(6)],
            &f.data[f.data.len().saturating_sub(6)..]
        );
    }
}
