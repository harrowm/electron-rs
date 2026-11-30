//! Build a menu and a series of disc images from a collection of Electron
//! tapes. See `plan_menu.md`.

use std::process::ExitCode;

fn main() -> ExitCode {
    match electron_rs::menu::cli::run(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) if message.starts_with("electron-menu:") => {
            print!("{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("electron-menu: {message}");
            ExitCode::from(2)
        }
    }
}
