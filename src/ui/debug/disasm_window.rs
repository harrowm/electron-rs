//! Disassembly around the program counter, with click-to-set breakpoints.

use crate::machine::Electron;
use eframe::egui::{self, Color32, RichText};
use m6502::disasm::disassemble;

use super::{Command, parse_hex};

const LINES: usize = 32;

pub struct State {
    follow_pc: bool,
    /// Where to start when not following the PC.
    start: u16,
    goto_text: String,
}

impl Default for State {
    fn default() -> Self {
        State {
            follow_pc: true,
            start: 0xC000,
            goto_text: String::new(),
        }
    }
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut State,
    electron: &mut Electron,
    commands: &mut Vec<Command>,
) {
    let pc = electron.cpu.regs.pc;

    ui.horizontal(|ui| {
        ui.checkbox(&mut state.follow_pc, "Follow PC");
        ui.add_enabled_ui(!state.follow_pc, |ui| {
            ui.label("Go to $");
            let response =
                ui.add(egui::TextEdit::singleline(&mut state.goto_text).desired_width(50.0));
            if response.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(addr) = parse_hex(&state.goto_text)
            {
                state.start = addr;
            }
        });
    });
    ui.label(RichText::new("Click ● to toggle a breakpoint. Right-click a line for more.").weak());
    ui.separator();

    let start = if state.follow_pc {
        start_before(pc, electron)
    } else {
        state.start
    };

    let mut addr = start;
    for _ in 0..LINES {
        let instruction = disassemble(addr, |a| electron.bus.peek(a));
        let bytes: String = (0..instruction.length)
            .map(|i| format!("{:02X} ", electron.bus.peek(addr.wrapping_add(i))))
            .collect();
        let has_breakpoint = electron.bus.debug.breakpoints.contains(&addr);

        ui.horizontal(|ui| {
            // Red: always stops. Orange: stops only if its condition holds.
            let condition = electron
                .bus
                .debug
                .conditions
                .get(&addr)
                .map(|c| c.to_string());
            let dot = RichText::new("●").color(match (has_breakpoint, &condition) {
                (false, _) => Color32::DARK_GRAY,
                (true, None) => Color32::RED,
                (true, Some(_)) => Color32::from_rgb(255, 160, 0),
            });
            let mut dot_response = ui.add(egui::Label::new(dot).sense(egui::Sense::click()));
            if let Some(condition) = &condition {
                dot_response = dot_response.on_hover_text(format!("Stops if {condition}"));
            }
            if dot_response.clicked() {
                electron.bus.debug.toggle_breakpoint(addr);
            }
            let mut text =
                RichText::new(format!("{addr:04X}  {bytes:<9} {}", instruction.text)).monospace();
            if addr == pc {
                text = text
                    .background_color(Color32::from_rgb(40, 80, 140))
                    .color(Color32::WHITE);
            }
            let line = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
            line.context_menu(|ui| {
                if ui.button("Run to here").clicked() {
                    commands.push(Command::RunTo(addr));
                    ui.close();
                }
                if ui.button("Set PC here").clicked() {
                    electron.cpu.regs.pc = addr;
                    ui.close();
                }
            });
        });
        addr = addr.wrapping_add(instruction.length);
    }
}

/// Find a start address a few instructions before `pc` that disassembles
/// cleanly onto `pc`, so you can see what led up to it. Machine code cannot be
/// disassembled backwards reliably, so we try a few starting points.
fn start_before(pc: u16, electron: &Electron) -> u16 {
    for back in (3..=12u16).rev() {
        let start = pc.wrapping_sub(back);
        let mut addr = start;
        while addr.wrapping_sub(start) < back {
            addr = addr.wrapping_add(disassemble(addr, |a| electron.bus.peek(a)).length);
        }
        if addr == pc {
            return start;
        }
    }
    pc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `LDA #5 ; STA $0200 ; JSR $2910 ; INC $0200 ; NOP` at $2900.
    fn atom_with_program() -> Electron {
        let mut electron = Electron::new();
        for (i, &byte) in [
            0xA9, 0x05, 0x8D, 0x00, 0x02, 0x20, 0x10, 0x29, 0xEE, 0x00, 0x02, 0xEA,
        ]
        .iter()
        .enumerate()
        {
            electron.bus.poke(0x2900 + i as u16, byte);
        }
        electron
    }

    #[test]
    fn the_listing_starts_on_an_instruction_boundary_that_leads_to_the_pc() {
        let electron = atom_with_program();
        // PC on the INC: the view should start earlier, on a boundary.
        let start = start_before(0x2908, &electron);
        assert!(start < 0x2908, "shows what came before");
        let mut addr = start;
        while addr < 0x2908 {
            addr += disassemble(addr, |a| electron.bus.peek(a)).length;
        }
        assert_eq!(
            addr, 0x2908,
            "and lands exactly on the PC, not in the middle of one"
        );
    }

    #[test]
    fn with_nothing_before_it_the_listing_starts_at_the_pc() {
        // All zeros before $0000+: BRK is one byte, so any start works; the
        // function must still return an address that reaches the PC.
        let electron = Electron::new();
        let start = start_before(0x0100, &electron);
        let mut addr = start;
        while addr < 0x0100 {
            addr += disassemble(addr, |a| electron.bus.peek(a)).length;
        }
        assert_eq!(addr, 0x0100);
    }

    fn draws(state: &mut State, electron: &mut Electron) -> Vec<Command> {
        let ctx = egui::Context::default();
        let mut commands = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show(ui, state, electron, &mut commands);
        });
        output.textures_delta.clear();
        commands
    }

    #[test]
    fn the_window_draws_following_the_pc_and_not() {
        let mut electron = atom_with_program();
        electron.cpu.regs.pc = 0x2908;
        electron.bus.debug.add_breakpoint(0x2905);
        let mut state = State::default();
        assert!(draws(&mut state, &mut electron).is_empty());
        state.follow_pc = false;
        state.start = 0x2900;
        assert!(draws(&mut state, &mut electron).is_empty());
    }
}
