//! electron-rs: an Acorn Electron emulator.

use std::path::PathBuf;

use electron_rs::cli;
use electron_rs::ui::app::ElectronApp;
use electron_rs::ui::settings::Settings;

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
    let mut options = match cli::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("electron-rs: {message}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    };
    if options.help {
        print!("{}", cli::USAGE);
        return Ok(());
    }
    if options.archive {
        // Get the collection once and build the card from it, then start as
        // if `--card` and `--run '*MENU\n'` had been given.
        let cache = electron_rs::menu::source::cache_folder(options.cache.as_deref());
        match electron_rs::menu::archive::prepare(&cache, options.rebuild_card, &|line| {
            eprintln!("electron-rs: {line}")
        }) {
            Ok(card) => {
                options.card.get_or_insert(card);
                options.run.get_or_insert_with(|| "*MENU\\n".to_string());
            }
            Err(message) => {
                eprintln!("electron-rs: --archive: {message}");
                std::process::exit(1);
            }
        }
    }
    let rom_dir = options.rom_dir.clone().unwrap_or_else(default_rom_dir);
    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Acorn Electron")
            .with_inner_size([1000.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Acorn Electron",
        native_options,
        Box::new(move |_cc| {
            let (settings, problem) = Settings::load();
            let mut app = ElectronApp::with_settings(rom_dir, options, settings, true);
            if let Some(problem) = problem {
                app.set_status(problem);
            }
            Ok(Box::new(app))
        }),
    )
}
