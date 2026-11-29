//! The state of the Electron's ULA: the beam, interrupts, registers, palette
//! and cassette.

use crate::machine::Electron;
use eframe::egui;

pub fn show(ui: &mut egui::Ui, electron: &mut Electron) {
    let bus = &electron.bus;
    let ula = &bus.ula;

    ui.heading("Video");
    ui.monospace(format!(
        "Mode {}   screen start {:04X}   fields drawn {}",
        ula.mode.number(),
        ula.screen_start(),
        ula.display.framebuffer.fields
    ));
    let beam = &ula.raster;
    ui.monospace(format!(
        "Beam: line {:3} tick {:3} of field {} ({} lines)",
        beam.line,
        beam.tick,
        beam.field,
        beam.lines_in_field()
    ));
    ui.monospace(format!("Machine time: {} ticks", bus.ticks));

    ui.separator();
    ui.heading("Interrupts (FE00)");
    let status = ula.interrupts.peek_status();
    ui.monospace(format!(
        "Status {status:02X}  enable {:02X}  IRQ {}",
        ula.interrupts.enable(),
        if ula.irq() || bus.external_irq {
            "LOW"
        } else {
            "high"
        }
    ));
    let names = [
        (0x04, "display end"),
        (0x08, "50 Hz"),
        (0x10, "rx full"),
        (0x20, "tx empty"),
        (0x40, "high tone"),
    ];
    let active: Vec<&str> = names
        .iter()
        .filter(|(bit, _)| status & bit != 0)
        .map(|(_, n)| *n)
        .collect();
    ui.monospace(format!(
        "Active: {}",
        if active.is_empty() {
            "none".into()
        } else {
            active.join(", ")
        }
    ));

    ui.separator();
    ui.heading("Registers");
    ui.monospace(format!(
        "ROM page {}   counter FE06 {:02X}   data FE04 {:02X}",
        ula.rom_page.number(),
        ula.counter,
        ula.data_shift
    ));
    ui.monospace(format!(
        "Comms {:?}   motor {}   caps {}",
        ula.comms, ula.motor as u8, ula.caps_led as u8
    ));
    let palette: Vec<String> = ula.palette.iter().map(|p| format!("{p:02X}")).collect();
    ui.monospace(format!("Palette FE08-FE0F: {}", palette.join(" ")));

    ui.separator();
    ui.heading("Cassette");
    let tape = &bus.tape;
    if tape.has_tape() {
        ui.monospace(format!(
            "Tape {:.0}% ({:.1} s played), signal {}",
            tape.progress() * 100.0,
            tape.seconds_played(),
            if tape.level() { "high" } else { "low" }
        ));
    } else {
        ui.monospace("No tape");
    }
    ui.monospace(format!("Recorded: {} chunks", tape.recorded().chunks.len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_draws() {
        let ctx = egui::Context::default();
        let mut electron = Electron::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui, &mut electron));
        output.textures_delta.clear();
        // And with an interrupt active and a tape fitted.
        electron
            .bus
            .ula
            .interrupts
            .raise(crate::machine::ula::interrupts::RTC);
        electron
            .bus
            .tape
            .insert(crate::machine::tape::TapeImage::default());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui, &mut electron));
        output.textures_delta.clear();
    }
}
