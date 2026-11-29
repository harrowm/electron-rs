//! electron-rs: an Acorn Electron emulator.

use std::path::PathBuf;

use electron_rs::ui::app::ElectronApp;

const USAGE: &str = "\
electron-rs: an Acorn Electron emulator

USAGE:
    electron-rs [OPTIONS] [ROM_DIR]

ARGS:
    ROM_DIR     folder holding os100.rom and basic2.rom (default: roms/, then
                the folder beside the program)

OPTIONS:
    -h, --help  show this message
";

/// Where the ROMs are if none were named: `roms/` here, or beside the program.
fn default_rom_dir() -> PathBuf {
    let here = PathBuf::from("roms");
    if here.join("os100.rom").exists() {
        return here;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("roms")))
        .filter(|dir| dir.join("os100.rom").exists())
        .unwrap_or(here)
}

fn main() -> eframe::Result {
    let mut rom_dir = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            other if other.starts_with('-') => {
                eprintln!("electron-rs: unknown option {other}\n\n{USAGE}");
                std::process::exit(2);
            }
            folder => rom_dir = Some(PathBuf::from(folder)),
        }
    }
    let rom_dir = rom_dir.unwrap_or_else(default_rom_dir);
    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Acorn Electron")
            .with_inner_size([1000.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Acorn Electron",
        native_options,
        Box::new(move |_cc| Ok(Box::new(ElectronApp::new(rom_dir)))),
    )
}
