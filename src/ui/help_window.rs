//! Help and About, in a window of the main window.
//!
//! The words are plain functions so they can be tested: every menu is
//! mentioned, and every special key.

use eframe::egui;

/// The special keys (the rest of the keyboard is the Electron's own).
pub fn key_table() -> Vec<(&'static str, &'static str)> {
    vec![
        ("F12", "BREAK (reset the Electron; RAM is kept)"),
        ("F10", "save a screenshot (a PNG in the current folder)"),
        ("F6 / F7", "quick save / quick load a save state"),
        ("F1", "this help"),
        ("Tab", "FUNC (the Electron's function key)"),
        ("End", "COPY"),
        ("Shift, Ctrl, Alt", "SHIFT, CTRL and FUNC"),
        ("Backspace / Delete", "DELETE"),
        ("; and '", "the Electron's ; and : keys"),
        (
            "Arrow keys",
            "the cursor keys (or the joystick, if switched on in Hardware)",
        ),
    ]
}

/// The menus and what they are for.
pub fn menu_help() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "File",
            "save screenshot, save and load a save state (or quick save with F6, quick load with F7), quit",
        ),
        (
            "Hardware",
            "fit the Plus 1 (joysticks, printer, cartridge slots) the Plus 3 (two disc drives, ADFS or DFS) or an SD card (MMFS, an .mmb file); keyboard joystick; save what was printed",
        ),
        (
            "Disc",
            "insert, eject and save a disc image in each Plus 3 drive (.adf .adl .ssd .dsd)",
        ),
        (
            "Tape",
            "insert a UEF tape, eject, rewind, save what the Electron recorded as a UEF; fast tape runs the machine flat out while a tape loads",
        ),
        ("Sound", "mute and volume"),
        (
            "Debug",
            "windows: CPU, disassembly, memory, breakpoints, instruction history, the command box (type help), the ULA's registers",
        ),
        ("Run", "BREAK, switch off and on again, pause/resume, speed"),
    ]
}

pub fn credits() -> Vec<&'static str> {
    vec![
        "electron-rs, an Acorn Electron emulator in Rust. Licence: GPL-3.0-or-later.",
        "The CPU is the m6502 crate.",
        "The ULA follows hoglet67's ElectronULA.vhd (ElectronFpga), checked against it cycle by cycle.",
        "Also drawn on: Elkulator (Sarah Walker), ElectrEm (Thomas Harte), MAME, CLK.",
        "The ROMs are copyright Acorn Computers; see the README.",
    ]
}

pub fn show_help(ui: &mut egui::Ui) {
    ui.heading("Keys");
    egui::Grid::new("keys").striped(true).show(ui, |ui| {
        for (key, what) in key_table() {
            ui.monospace(key);
            ui.label(what);
            ui.end_row();
        }
    });
    ui.separator();
    ui.heading("Menus");
    for (menu, what) in menu_help() {
        ui.horizontal_wrapped(|ui| {
            ui.strong(menu);
            ui.label(what);
        });
    }
}

pub fn show_about(ui: &mut egui::Ui) {
    ui.heading("electron-rs");
    ui.label(concat!("version ", env!("CARGO_PKG_VERSION")));
    for line in credits() {
        ui.label(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_special_keys_are_all_explained() {
        let keys: String = key_table()
            .iter()
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
            .join(" ");
        for key in ["F12", "F10", "F6", "F7", "F1", "Tab", "End"] {
            assert!(keys.contains(key), "{key}");
        }
    }

    #[test]
    fn every_menu_is_described() {
        let menus: Vec<&str> = menu_help().iter().map(|(m, _)| *m).collect();
        for menu in ["File", "Hardware", "Disc", "Tape", "Sound", "Debug", "Run"] {
            assert!(menus.contains(&menu), "{menu}");
        }
    }

    #[test]
    fn the_windows_draw() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_help(ui);
            show_about(ui);
        });
        output.textures_delta.clear();
        assert!(credits().iter().any(|c| c.contains("ElectronULA")));
    }
}
