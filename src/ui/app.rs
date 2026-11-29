//! The main window: the picture, a menu, and the loop that runs the Electron
//! in step with the wall clock.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Key, TextureHandle, TextureOptions, Vec2};

use super::keymap::KeyMap;
use super::logic::{self, TickDebt};
use super::screenshot;
use crate::machine::Electron;
use crate::machine::ula::display::{HEIGHT, WIDTH};

/// Speeds on the Run menu.
const SPEEDS: [(f32, &str); 5] = [
    (0.25, "25%"),
    (0.5, "50%"),
    (1.0, "100% (real time)"),
    (2.0, "200%"),
    (10.0, "1000%"),
];

pub struct ElectronApp {
    pub electron: Electron,
    rom_dir: PathBuf,
    rom_error: Option<String>,
    keymap: KeyMap,
    texture: Option<TextureHandle>,
    paused: bool,
    speed: f32,
    debt: TickDebt,
    last_update: Option<Instant>,
    /// How fast we are really running, as a multiple of real time.
    achieved: f64,
    window_start: Instant,
    window_ticks: u64,
    status: String,
}

impl ElectronApp {
    pub fn new(rom_dir: PathBuf) -> Self {
        let mut electron = Electron::new();
        let rom_error = electron.load_roms(&rom_dir).err().map(|e| e.to_string());
        ElectronApp {
            electron,
            rom_dir,
            rom_error,
            keymap: KeyMap::default(),
            texture: None,
            paused: false,
            speed: 1.0,
            debt: TickDebt::default(),
            last_update: None,
            achieved: 0.0,
            window_start: Instant::now(),
            window_ticks: 0,
            status: String::new(),
        }
    }

    fn running(&self) -> bool {
        self.rom_error.is_none() && !self.paused
    }

    /// Run the Electron for the real time that has passed.
    fn run_emulation(&mut self) {
        let now = Instant::now();
        let elapsed = self
            .last_update
            .replace(now)
            .map_or(0.0, |t| (now - t).as_secs_f64());
        if !self.running() {
            self.debt.forget();
            return;
        }
        self.debt.owe(elapsed, self.speed);
        let deadline = now + std::time::Duration::from_millis(12);
        let start_ticks = self.electron.bus.ticks;
        while let Some(slice) = self.debt.next_slice() {
            let before = self.electron.bus.ticks;
            self.electron.run_until(before + slice);
            self.debt.paid(self.electron.bus.ticks - before);
            if Instant::now() >= deadline {
                self.debt.forget_backlog(); // too slow: do not spiral
                break;
            }
        }
        self.window_ticks += self.electron.bus.ticks - start_ticks;
        let window = self.window_start.elapsed().as_secs_f64();
        if window >= 1.0 {
            self.achieved = logic::achieved_speed(self.window_ticks, window);
            self.window_ticks = 0;
            self.window_start = Instant::now();
        }
    }

    fn update_keyboard(&mut self, ctx: &egui::Context) {
        let (keys_down, modifiers, screenshot_key) =
            ctx.input(|i| (i.keys_down.clone(), i.modifiers, i.key_pressed(Key::F10)));
        let held = keys_down.into_iter().collect();
        let brk = logic::apply_keys(
            &mut self.electron.bus.keyboard,
            &self.keymap,
            &held,
            modifiers,
        );
        if brk && self.running() {
            self.electron.reset();
        }
        if screenshot_key {
            self.save_screenshot();
        }
    }

    fn save_screenshot(&mut self) {
        let rgba = self.electron.bus.ula.display.framebuffer.to_rgba();
        // The picture is shown twice as tall as it is stored (a PAL line is
        // twice as high as a pixel is wide), so the file is too.
        let doubled: Vec<u8> = rgba
            .chunks(WIDTH * 4)
            .flat_map(|row| [row, row])
            .flatten()
            .copied()
            .collect();
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let name = screenshot::file_name(seconds);
        self.status = match screenshot::encode_png(WIDTH as u32, 2 * HEIGHT as u32, &doubled)
            .and_then(|bytes| std::fs::write(&name, bytes).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("Saved {name}"),
            Err(e) => format!("Could not save the screenshot: {e}"),
        };
    }

    fn upload_screen(&mut self, ctx: &egui::Context) -> TextureHandle {
        let rgba = self.electron.bus.ula.display.framebuffer.to_rgba();
        let image = egui::ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], &rgba);
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("electron-screen", image, TextureOptions::NEAREST))
            }
        }
        self.texture.clone().unwrap()
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Save screenshot (F10)").clicked() {
                    self.save_screenshot();
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Run", |ui| {
                if ui.button("BREAK (F12)").clicked() {
                    self.electron.reset();
                    ui.close();
                }
                if ui.button("Switch off and on again").clicked() {
                    self.electron.power_on();
                    ui.close();
                }
                ui.checkbox(&mut self.paused, "Pause");
                ui.separator();
                for (value, label) in SPEEDS {
                    ui.radio_value(&mut self.speed, value, label);
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let ula = &self.electron.bus.ula;
            ui.label(format!("MODE {}", ula.mode.number()));
            ui.separator();
            if self.paused {
                ui.label("paused");
            } else {
                ui.label(format!("{:.0}% of real time", self.achieved * 100.0));
            }
            if !self.status.is_empty() {
                ui.separator();
                ui.label(&self.status);
            }
        });
    }

    fn screen(&mut self, ui: &mut egui::Ui) {
        if let Some(message) = self.rom_error.clone() {
            ui.vertical_centered(|ui| {
                ui.heading("Cannot start the Electron");
                ui.label(message);
                ui.label(format!(
                    "Put os100.rom and basic2.rom in {}",
                    self.rom_dir.display()
                ));
            });
            return;
        }
        let texture = self.upload_screen(ui.ctx());
        let available = ui.available_size();
        // 640 x 256 stored; shown twice as tall.
        let picture = (WIDTH as f32, 2.0 * HEIGHT as f32);
        let scale = logic::integer_scale((available.x, available.y), picture);
        let size = Vec2::new(picture.0, picture.1) * scale;
        ui.centered_and_justified(|ui| {
            ui.add(egui::Image::new((texture.id(), size)));
        });
    }
}

impl eframe::App for ElectronApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_keyboard(ctx);
        self.run_emulation();
        ctx.request_repaint(); // keep emulating even when nothing else changes
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| self.screen(ui));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Option<ElectronApp> {
        let roms = PathBuf::from("roms");
        roms.join("os100.rom")
            .exists()
            .then(|| ElectronApp::new(roms))
    }

    /// Draw the main panels once, as `ui` does, without a real window.
    fn draw(app: &mut ElectronApp, ctx: &egui::Context) {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::Panel::top("menu").show(ui, |ui| app.menu_bar(ui));
            egui::Panel::bottom("status").show(ui, |ui| app.status_bar(ui));
            egui::CentralPanel::default().show(ui, |ui| app.screen(ui));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn the_window_draws_running_paused_and_without_roms() {
        let Some(mut app) = app() else { return };
        let ctx = egui::Context::default();
        draw(&mut app, &ctx);
        app.paused = true;
        draw(&mut app, &ctx);
        let mut broken = ElectronApp::new(PathBuf::from("no/such/folder"));
        assert!(broken.rom_error.is_some());
        draw(&mut broken, &ctx);
        assert!(!broken.running());
    }

    #[test]
    fn emulation_follows_the_wall_clock_and_stops_when_paused() {
        let Some(mut app) = app() else { return };
        app.run_emulation(); // first call only starts the clock
        let t0 = app.electron.bus.ticks;
        std::thread::sleep(std::time::Duration::from_millis(30));
        app.run_emulation();
        let ran = app.electron.bus.ticks - t0;
        assert!(
            ran > 20_000 && ran < 140_000,
            "ran {ran} ticks in about 30 ms"
        );
        app.paused = true;
        let t1 = app.electron.bus.ticks;
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.run_emulation();
        assert_eq!(app.electron.bus.ticks, t1);
    }

    #[test]
    fn a_screenshot_is_written_as_a_png_of_the_doubled_picture() {
        let Some(mut app) = app() else { return };
        let dir = std::env::temp_dir().join(format!("electron-rs-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        app.save_screenshot();
        std::env::set_current_dir(old).unwrap();
        assert!(app.status.starts_with("Saved electron-"), "{}", app.status);
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let decoder = png::Decoder::new(std::io::Cursor::new(std::fs::read(&file).unwrap()));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (640, 512));
        std::fs::remove_dir_all(dir).ok();
    }
}
