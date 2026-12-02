//! The main window: the picture, a menu, and the loop that runs the Electron
//! in step with the wall clock.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Key, TextureHandle, TextureOptions, Vec2};

use super::audio::AudioOutput;
use super::debug::{Command, DebugWindows};
use super::help_window;
use super::keymap::KeyMap;
use super::logic::{self, TickDebt};
use super::screenshot;
use super::settings::Settings;
use super::typist::Typist;
use crate::cli::Options;
use crate::machine::Electron;
use crate::machine::debug_session::DebugSession;
use crate::machine::disk::DiskImage;
use crate::machine::electron::{CLOCK_HZ, DiscRoms};
use crate::machine::sdcard::{Backing, SdCard};
use crate::machine::snapshot;
use crate::machine::tape::TapeImage;
use crate::machine::ula::display::{HEIGHT, WIDTH};

/// Speeds on the Run menu.
/// Frames the machine runs before `--run` starts typing (the OS banner, and MMFS
/// looking for its card, take about this long).
const RUN_DELAY_FRAMES: u64 = 600;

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
    /// The host keys held down, by position on the keyboard (see `update_keyboard`).
    held_keys: std::collections::HashSet<Key>,
    texture: Option<TextureHandle>,
    /// Running or stopped, and why; the debugger's view of the machine.
    session: DebugSession,
    debug_windows: DebugWindows,
    speed: f32,
    debt: TickDebt,
    last_update: Option<Instant>,
    /// How fast we are really running, as a multiple of real time.
    achieved: f64,
    window_start: Instant,
    window_ticks: u64,
    status: String,
    audio: Option<AudioOutput>,
    muted: bool,
    volume: f32,
    /// Run at top speed while the tape is playing.
    fast_tape: bool,
    /// The arrow keys and Space work the Plus 1's joystick.
    joystick_keys: bool,
    dfs_first: bool,
    /// The SD card file fitted, if any.
    card_path: Option<PathBuf>,
    /// Types what `--run` asked for.
    typist: Typist,
    /// The last quick save (F6), in memory.
    quick_state: Option<Vec<u8>>,
    help_open: bool,
    about_open: bool,
    /// What the settings file last held; written again only when it changes.
    saved_settings: Settings,
    /// Write the settings file? (Not in tests.)
    persist: bool,
}

impl ElectronApp {
    /// The default settings, and nothing remembered (what the tests use).
    pub fn new(rom_dir: PathBuf, options: Options) -> Self {
        Self::with_settings(rom_dir, options, Settings::default(), false)
    }

    /// Start with these settings (the command line wins over them). `persist`
    /// says whether to write the settings file when they change.
    pub fn with_settings(
        rom_dir: PathBuf,
        options: Options,
        settings: Settings,
        persist: bool,
    ) -> Self {
        let mut electron = Electron::new();
        let rom_error = electron.load_roms(&rom_dir).err().map(|e| e.to_string());
        // No sound card (or no permission to open it) is not an error.
        // (And never in the tests: they must not touch the sound card.)
        let audio = if cfg!(test) {
            None
        } else {
            AudioOutput::new().ok()
        };
        if let Some(audio) = &audio {
            electron
                .bus
                .sampler
                .set_sample_rate(CLOCK_HZ, audio.sample_rate() as f64);
            electron.bus.sampler.enabled = true;
        }
        let mut app = ElectronApp {
            electron,
            rom_dir,
            rom_error,
            keymap: KeyMap::default(),
            held_keys: Default::default(),
            texture: None,
            session: DebugSession::default(),
            debug_windows: DebugWindows::default(),
            speed: 1.0,
            debt: TickDebt::default(),
            last_update: None,
            achieved: 0.0,
            window_start: Instant::now(),
            window_ticks: 0,
            status: String::new(),
            audio,
            muted: settings.muted,
            volume: settings.volume,
            fast_tape: settings.fast_tape,
            joystick_keys: settings.joystick_keys,
            dfs_first: settings.dfs_first,
            card_path: None,
            typist: Typist::default(),
            quick_state: None,
            help_open: false,
            about_open: false,
            saved_settings: settings.clone(),
            persist,
        };
        app.speed = settings.speed;
        if rom_error_free(&app) {
            if settings.plus1 && !options.no_plus1 {
                app.set_plus1(true);
            }
            app.dfs_first = settings.dfs_first || options.dfs;
            // A Plus 3 makes ADFS the default filing system, and `CHAIN ""` then
            // asks the disc for a file with no name ("Bad name"). So a tape on
            // the command line, with no disc and no request for the Plus 3, means
            // a plain tape machine for this run, whatever was saved.
            let asks_for_a_disc =
                options.plus3 || options.dfs || options.disks.iter().any(Option::is_some);
            let tape_or_card = options.tape.is_some() || options.card.is_some();
            if asks_for_a_disc || (settings.plus3 && !tape_or_card) {
                app.set_plus3(true);
            } else if settings.plus3 {
                app.status = "Plus 3 left off for this run (add --plus3 to have it)".into();
            }
            if let Some(card) = options.card.as_ref().or(settings.card.as_ref()) {
                app.set_card(card);
            }
            for (drive, path) in options.disks.iter().enumerate() {
                if let Some(path) = path {
                    app.insert_disk_file(drive, path);
                }
            }
        }
        if let Some(tape) = options.tape {
            let note = std::mem::take(&mut app.status);
            app.insert_tape_file(&tape);
            if !note.is_empty() {
                app.status = format!("{} ({note})", app.status);
            }
        }
        if let Some(text) = &options.run {
            let from = app.electron.bus.ticks
                + RUN_DELAY_FRAMES * crate::machine::electron::TICKS_PER_FRAME;
            app.typist.type_text(&super::typist::unescape(text), from);
        }
        // What the command line changed for this run is not written to the
        // settings file by itself.
        app.saved_settings = app.settings();
        if options.debug {
            let windows = &mut app.debug_windows;
            windows.show_cpu = true;
            windows.show_disassembly = true;
            windows.show_memory = true;
            windows.show_breakpoints = true;
            windows.show_console = true;
            windows.show_history = true;
            windows.show_hardware = true;
        }
        app
    }

    pub fn set_status(&mut self, message: String) {
        self.status = message;
    }

    /// The settings as they are now.
    pub fn settings(&self) -> Settings {
        Settings {
            plus1: self.electron.bus.plus1.is_some(),
            plus3: self.electron.bus.plus3.is_some(),
            dfs_first: self.dfs_first,
            card: self.card_path.clone(),
            volume: self.volume,
            muted: self.muted,
            fast_tape: self.fast_tape,
            joystick_keys: self.joystick_keys,
            speed: self.speed,
        }
    }

    /// Write the settings file if they changed (and not mid-drag of a slider).
    fn save_settings_if_changed(&mut self, ctx: &egui::Context) {
        if !self.persist || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let now = self.settings();
        if now != self.saved_settings {
            if let Err(e) = now.save() {
                self.status = format!("Cannot save the settings: {e}");
            }
            self.saved_settings = now;
        }
    }

    /// Freeze the machine to memory (F6).
    pub fn quick_save(&mut self) {
        match snapshot::save(&self.electron) {
            Ok(bytes) => {
                self.quick_state = Some(bytes);
                self.status = "Quick saved".to_string();
            }
            Err(e) => self.status = format!("Cannot save the state: {e}"),
        }
    }

    /// Bring the quick save back (F7).
    pub fn quick_load(&mut self) {
        let Some(bytes) = self.quick_state.clone() else {
            self.status = "Nothing quick saved yet (F6)".to_string();
            return;
        };
        self.apply_state(&bytes, "Quick loaded");
    }

    pub fn save_state_file(&mut self, path: &std::path::Path) {
        self.status = match snapshot::save(&self.electron)
            .and_then(|bytes| std::fs::write(path, bytes).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("State saved: {}", path.display()),
            Err(e) => format!("Cannot save {}: {e}", path.display()),
        };
    }

    pub fn load_state_file(&mut self, path: &std::path::Path) {
        match std::fs::read(path) {
            Ok(bytes) => self.apply_state(&bytes, &format!("State loaded: {}", path.display())),
            Err(e) => self.status = format!("Cannot read {}: {e}", path.display()),
        }
    }

    fn apply_state(&mut self, bytes: &[u8], done: &str) {
        self.status = match snapshot::load(&mut self.electron, bytes, &self.rom_dir) {
            Ok(()) => {
                self.restart_audio();
                done.to_string()
            }
            Err(e) => format!("Cannot load the state: {e}"),
        };
    }

    /// Fit or remove the Plus 1 (and start the machine afresh).
    pub fn set_plus1(&mut self, on: bool) {
        if on {
            if let Err(e) = self.electron.fit_plus1(&self.rom_dir) {
                self.status = format!("Cannot fit the Plus 1: {e}");
                return;
            }
        } else {
            self.electron.remove_plus1();
        }
        self.restart();
    }

    /// Put an SD card (an MMB file, written in place) in the machine, with the
    /// MMFS ROM, and start it afresh.
    pub fn set_card(&mut self, path: &std::path::Path) {
        let result = Backing::open(path)
            .map_err(|e| e.to_string())
            .and_then(|backing| {
                self.electron
                    .fit_card(&self.rom_dir, SdCard::new(backing))
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(()) => {
                self.card_path = Some(path.to_path_buf());
                self.status = format!("SD card: {}", path.display());
                self.restart();
            }
            Err(e) => self.status = format!("Cannot fit the SD card: {e}"),
        }
    }

    /// Take the SD card out (and start the machine afresh).
    pub fn remove_card(&mut self) {
        self.electron.remove_card();
        self.card_path = None;
        self.restart();
    }

    /// Fit or remove the Plus 3 (and start the machine afresh).
    pub fn set_plus3(&mut self, on: bool) {
        if on {
            let roms = DiscRoms {
                dfs_first: self.dfs_first,
                ..DiscRoms::default()
            };
            if let Err(e) = self.electron.fit_plus3(&self.rom_dir, roms) {
                self.status = format!("Cannot fit the Plus 3: {e}");
                return;
            }
        } else {
            self.electron.remove_plus3();
        }
        self.restart();
    }

    fn restart(&mut self) {
        self.electron.power_on();
        self.restart_audio();
    }

    /// Put the disc image in `path` in drive 0 or 1 of the Plus 3.
    pub fn insert_disk_file(&mut self, drive: usize, path: &std::path::Path) {
        let name = path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().to_string());
        let result = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| DiskImage::from_file(&name, bytes))
            .and_then(|image| self.electron.insert_disk(drive, image));
        self.status = match result {
            Ok(()) => format!("Drive {drive}: {name}"),
            Err(e) => format!("Cannot use {}: {e}", path.display()),
        };
    }

    /// Write the disc in a drive (with what the Electron has saved to it) to a file.
    pub fn save_disk_file(&mut self, drive: usize, path: &std::path::Path) {
        let image = self
            .electron
            .bus
            .plus3
            .as_ref()
            .and_then(|p| p.drives.get(drive))
            .and_then(|d| d.as_ref());
        self.status = match image {
            None => format!("Drive {drive} is empty"),
            Some(image) => match std::fs::write(path, image.to_bytes()) {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("Cannot save {}: {e}", path.display()),
            },
        };
    }

    /// Put the tape in `path` (a UEF file, plain or gzipped) in the recorder.
    pub fn insert_tape_file(&mut self, path: &std::path::Path) {
        let result = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| TapeImage::from_uef(&bytes));
        self.status = match result {
            Ok(image) => {
                self.electron.bus.tape.insert(image);
                format!("Tape inserted: {}", path.display())
            }
            Err(e) => format!("Cannot use {}: {e}", path.display()),
        };
    }

    /// Write what the Electron has recorded to `path` as a UEF file.
    pub fn save_recording(&mut self, path: &std::path::Path) {
        let image = self.electron.bus.tape.recorded();
        self.status = if image.chunks.is_empty() {
            "Nothing has been recorded".to_string()
        } else {
            match std::fs::write(path, image.to_uef()) {
                Ok(()) => format!("Recording saved: {}", path.display()),
                Err(e) => format!("Cannot save {}: {e}", path.display()),
            }
        };
    }

    /// Throw away queued sound so a jump in the speaker level (a restart) is
    /// not heard as a click.
    fn restart_audio(&self) {
        if let Some(audio) = &self.audio {
            audio.clear();
        }
    }

    /// Hand the sound made since last time to the sound card.
    fn play_sound(&mut self) {
        let samples = self.electron.bus.sampler.take_samples();
        if let Some(audio) = &self.audio
            && logic::sound_is_audible(self.muted, self.effective_speed())
        {
            audio.push(&logic::centred_samples(&samples, self.volume));
        }
    }

    /// The speed we really run at: the slider, or flat out while a tape loads.
    fn effective_speed(&self) -> f32 {
        let tape = &self.electron.bus.tape;
        // A tape playing, or the shim holding the CPU for the time a tape would take.
        let playing = (tape.has_tape() && self.electron.bus.ula.motor && !tape.at_end())
            || self.electron.shim_stalling();
        logic::effective_speed(self.speed, self.fast_tape, playing)
    }

    fn running(&self) -> bool {
        self.rom_error.is_none() && self.session.running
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
        self.debt.owe(elapsed, self.effective_speed());
        let deadline = now + std::time::Duration::from_millis(12);
        let start_ticks = self.electron.bus.ticks;
        while let Some(slice) = self.debt.next_slice() {
            let before = self.electron.bus.ticks;
            let stopped = self.session.run_ticks(&mut self.electron, slice);
            self.debt.paid(self.electron.bus.ticks - before);
            if stopped {
                self.debt.forget(); // a breakpoint: stay stopped
                break;
            }
            if Instant::now() >= deadline {
                self.debt.forget_backlog(); // too slow: do not spiral
                break;
            }
        }
        self.play_sound();
        self.window_ticks += self.electron.bus.ticks - start_ticks;
        let window = self.window_start.elapsed().as_secs_f64();
        if window >= 1.0 {
            self.achieved = logic::achieved_speed(self.window_ticks, window);
            self.window_ticks = 0;
            self.window_start = Instant::now();
        }
    }

    fn update_keyboard(&mut self, ctx: &egui::Context) {
        let (events, modifiers, screenshot_key, quick_save, quick_load, help_key) =
            ctx.input(|i| {
                (
                    i.events.clone(),
                    i.modifiers,
                    i.key_pressed(Key::F10),
                    i.key_pressed(Key::F6),
                    i.key_pressed(Key::F7),
                    i.key_pressed(Key::F1),
                )
            });
        // Keys are tracked by their position (`physical_key`), not by what they type:
        // with Shift down the `1` key arrives as `!`, and the keymap is by position.
        for event in events {
            match event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    ..
                } => {
                    let key = physical_key.unwrap_or(key);
                    if pressed {
                        self.held_keys.insert(key);
                    } else {
                        self.held_keys.remove(&key);
                    }
                }
                egui::Event::WindowFocused(false) => self.held_keys.clear(),
                _ => {}
            }
        }
        let mut held = self.held_keys.clone();
        if self.joystick_keys
            && let Some(plus1) = &mut self.electron.bus.plus1
        {
            plus1.sticks[0] = logic::stick_from_keys(&held);
            // The arrow keys steer the stick instead of typing cursor keys;
            // Space is fire and still types a space.
            for key in [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ] {
                held.remove(&key);
            }
        }
        let brk = logic::apply_keys(
            &mut self.electron.bus.keyboard,
            &self.keymap,
            &held,
            modifiers,
        );
        // The typist's keys go in after the host's, which clear the matrix.
        self.typist
            .update(self.electron.bus.ticks, &mut self.electron.bus.keyboard);
        if brk && self.running() {
            self.electron.reset();
            self.restart_audio();
        }
        if screenshot_key {
            self.save_screenshot();
        }
        if quick_save {
            self.quick_save();
        }
        if quick_load {
            self.quick_load();
        }
        if help_key {
            self.help_open = !self.help_open;
        }
    }

    fn save_screenshot(&mut self) {
        self.save_screenshot_in(std::path::Path::new("."));
    }

    /// Save the picture as a PNG in `folder`.
    fn save_screenshot_in(&mut self, folder: &std::path::Path) {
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
            .and_then(|bytes| std::fs::write(folder.join(&name), bytes).map_err(|e| e.to_string()))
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
                if ui.button("Save state...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("electron.state")
                        .save_file()
                    {
                        self.save_state_file(&path);
                    }
                    ui.close();
                }
                if ui.button("Load state...").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        self.load_state_file(&path);
                    }
                    ui.close();
                }
                if ui.button("Quick save (F6)").clicked() {
                    self.quick_save();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        self.quick_state.is_some(),
                        egui::Button::new("Quick load (F7)"),
                    )
                    .clicked()
                {
                    self.quick_load();
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Hardware", |ui| {
                let mut plus1 = self.electron.bus.plus1.is_some();
                if ui
                    .checkbox(&mut plus1, "Plus 1 (joysticks, printer, cartridges)")
                    .changed()
                {
                    self.set_plus1(plus1);
                }
                let mut plus3 = self.electron.bus.plus3.is_some();
                if ui
                    .checkbox(&mut plus3, "Plus 3 (disc drives, ADFS)")
                    .changed()
                {
                    self.set_plus3(plus3);
                }
                let mut dfs_first = self.dfs_first;
                if ui
                    .add_enabled(
                        plus3,
                        egui::Checkbox::new(&mut dfs_first, "Start the Plus 3 in DFS, not ADFS"),
                    )
                    .changed()
                {
                    self.dfs_first = dfs_first;
                    self.set_plus3(true);
                }
                ui.menu_button("SD card (MMFS)", |ui| {
                    match &self.card_path {
                        Some(path) => ui.label(format!("Fitted: {}", path.display())),
                        None => ui.label("No card fitted"),
                    };
                    if ui.button("Choose a card file (.mmb)...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("MMB card image", &["mmb"])
                            .pick_file()
                        {
                            self.set_card(&path);
                        }
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            self.card_path.is_some(),
                            egui::Button::new("Remove the card"),
                        )
                        .clicked()
                    {
                        self.remove_card();
                        ui.close();
                    }
                });
                ui.label("(changing any of these switches the Electron off and on)");
                ui.separator();
                ui.add_enabled(
                    self.electron.bus.plus1.is_some(),
                    egui::Checkbox::new(
                        &mut self.joystick_keys,
                        "Joystick on the arrow keys and Space",
                    ),
                );
                let has_printer = self
                    .electron
                    .bus
                    .plus1
                    .as_ref()
                    .is_some_and(|p| !p.printer.is_empty());
                if ui
                    .add_enabled(has_printer, egui::Button::new("Save printer output..."))
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("printer.txt")
                        .save_file()
                    {
                        let bytes = self
                            .electron
                            .bus
                            .plus1
                            .as_mut()
                            .map(|p| p.take_printer_output());
                        self.status = match bytes.map(|b| std::fs::write(&path, b)) {
                            Some(Ok(())) => format!("Printer output saved: {}", path.display()),
                            Some(Err(e)) => format!("Cannot save: {e}"),
                            None => String::new(),
                        };
                    }
                    ui.close();
                }
            });
            ui.menu_button("Disc", |ui| {
                let fitted = self.electron.bus.plus3.is_some();
                if !fitted {
                    ui.label("Fit the Plus 3 from the Hardware menu");
                }
                for drive in 0..2usize {
                    let loaded = self
                        .electron
                        .bus
                        .plus3
                        .as_ref()
                        .is_some_and(|p| p.drives[drive].is_some());
                    ui.menu_button(format!("Drive {drive}"), |ui| {
                        if ui
                            .add_enabled(fitted, egui::Button::new("Insert disc..."))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter(
                                    "Disc image",
                                    &["adf", "adl", "adm", "ads", "ssd", "dsd"],
                                )
                                .pick_file()
                            {
                                self.insert_disk_file(drive, &path);
                            }
                            ui.close();
                        }
                        if ui.add_enabled(loaded, egui::Button::new("Eject")).clicked() {
                            self.electron.eject_disk(drive);
                            self.status = format!("Drive {drive} ejected");
                            ui.close();
                        }
                        if ui
                            .add_enabled(loaded, egui::Button::new("Save disc image..."))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new().save_file() {
                                self.save_disk_file(drive, &path);
                            }
                            ui.close();
                        }
                    });
                }
            });
            ui.menu_button("Tape", |ui| {
                if ui.button("Insert tape...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("UEF tape", &["uef", "gz"])
                        .pick_file()
                    {
                        self.insert_tape_file(&path);
                    }
                    ui.close();
                }
                let has_tape = self.electron.bus.tape.has_tape();
                if ui
                    .add_enabled(has_tape, egui::Button::new("Eject"))
                    .clicked()
                {
                    self.electron.bus.tape.eject();
                    self.status = "Tape ejected".to_string();
                    ui.close();
                }
                if ui
                    .add_enabled(has_tape, egui::Button::new("Rewind"))
                    .clicked()
                {
                    self.electron.bus.tape.rewind();
                    self.status = "Tape rewound".to_string();
                    ui.close();
                }
                ui.separator();
                ui.checkbox(&mut self.fast_tape, "Fast tape (full speed while loading)");
                let recorded = !self.electron.bus.tape.recorded().chunks.is_empty();
                if ui
                    .add_enabled(recorded, egui::Button::new("Save recording as UEF..."))
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("recording.uef")
                        .save_file()
                    {
                        self.save_recording(&path);
                    }
                    ui.close();
                }
            });
            ui.menu_button("Debug", |ui| {
                let windows = &mut self.debug_windows;
                ui.checkbox(&mut windows.show_cpu, "CPU");
                ui.checkbox(&mut windows.show_disassembly, "Disassembly");
                ui.checkbox(&mut windows.show_memory, "Memory");
                ui.checkbox(&mut windows.show_breakpoints, "Breakpoints");
                ui.checkbox(&mut windows.show_console, "Command box");
                ui.checkbox(&mut windows.show_history, "Instruction history");
                ui.checkbox(&mut windows.show_hardware, "ULA registers");
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Help (F1)").clicked() {
                    self.help_open = true;
                    ui.close();
                }
                if ui.button("About").clicked() {
                    self.about_open = true;
                    ui.close();
                }
            });
            ui.menu_button("Sound", |ui| {
                ui.checkbox(&mut self.muted, "Mute");
                ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).text("Volume"));
                if self.audio.is_none() {
                    ui.label("(no sound device)");
                }
            });
            ui.menu_button("Run", |ui| {
                if ui.button("BREAK (F12)").clicked() {
                    self.electron.reset();
                    self.restart_audio();
                    ui.close();
                }
                if ui.button("Switch off and on again").clicked() {
                    self.electron.power_on();
                    self.restart_audio();
                    ui.close();
                }
                let (label, command) = if self.session.running {
                    ("Pause", Command::Pause)
                } else {
                    ("Resume", Command::Run)
                };
                if ui.button(label).clicked() {
                    self.session.execute(&mut self.electron, command);
                    ui.close();
                }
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
            if !self.session.running {
                ui.label(match &self.session.stop_message {
                    Some(message) => format!("stopped: {message}"),
                    None => "paused".to_string(),
                });
            } else {
                ui.label(format!("{:.0}% of real time", self.achieved * 100.0));
            }
            let tape = &self.electron.bus.tape;
            if tape.has_tape() {
                ui.separator();
                let motor = if self.electron.bus.ula.motor {
                    " (motor on)"
                } else {
                    ""
                };
                ui.label(format!("Tape {:.0}%{motor}", tape.progress() * 100.0));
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
        self.save_settings_if_changed(ctx);
        ctx.request_repaint(); // keep emulating even when nothing else changes
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| self.screen(ui));
        egui::Window::new("Help")
            .open(&mut self.help_open)
            .show(ui.ctx(), help_window::show_help);
        egui::Window::new("About")
            .open(&mut self.about_open)
            .show(ui.ctx(), help_window::show_about);
        // The debugger's windows, and what the user asked them to do.
        let commands = self
            .debug_windows
            .show(ui.ctx(), &mut self.electron, &mut self.session);
        for command in commands {
            self.session.execute(&mut self.electron, command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Option<ElectronApp> {
        let roms = PathBuf::from("roms");
        roms.join("os100.rom")
            .exists()
            .then(|| ElectronApp::new(roms, Options::default()))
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
        app.session.running = false;
        draw(&mut app, &ctx);
        app.session.stop_message = Some("Breakpoint at $C000".into());
        draw(&mut app, &ctx);
        let mut broken = ElectronApp::new(PathBuf::from("no/such/folder"), Options::default());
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
            // A loaded machine may oversleep, but a stall is capped at 0.1 s.
            ran > 20_000 && ran <= 200_000,
            "ran {ran} ticks in about 30 ms"
        );
        app.session.running = false;
        let t1 = app.electron.bus.ticks;
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.run_emulation();
        assert_eq!(app.electron.bus.ticks, t1);
    }

    #[test]
    fn a_playing_tape_runs_at_full_speed_if_fast_tape_is_on() {
        let Some(mut app) = app() else { return };
        assert_eq!(app.effective_speed(), 1.0);
        let image = TapeImage {
            chunks: vec![crate::machine::tape::TapeChunk::Carrier { cycles: 100 }],
        };
        app.electron.bus.tape.insert(image);
        assert_eq!(app.effective_speed(), 1.0, "the motor is off");
        app.electron.bus.ula.write(0xFE07, 0x40); // motor on
        assert_eq!(app.effective_speed(), logic::MAX_SPEED);
        app.fast_tape = false;
        assert_eq!(app.effective_speed(), 1.0);
    }

    #[test]
    fn tapes_are_inserted_from_files_and_bad_ones_are_reported() {
        let Some(mut app) = app() else { return };
        let dir = std::env::temp_dir().join(format!("electron-rs-tape-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.uef");
        let image = TapeImage {
            chunks: vec![crate::machine::tape::TapeChunk::Byte(1)],
        };
        std::fs::write(&good, image.to_uef()).unwrap();
        app.insert_tape_file(&good);
        assert!(app.status.starts_with("Tape inserted"), "{}", app.status);
        assert!(app.electron.bus.tape.has_tape());
        let bad = dir.join("bad.uef");
        std::fs::write(&bad, b"junk").unwrap();
        app.insert_tape_file(&bad);
        assert!(app.status.starts_with("Cannot use"), "{}", app.status);
        app.insert_tape_file(&dir.join("missing.uef"));
        assert!(app.status.starts_with("Cannot use"));
        // Nothing recorded yet; then something is.
        let out = dir.join("out.uef");
        app.save_recording(&out);
        assert_eq!(app.status, "Nothing has been recorded");
        app.electron
            .bus
            .tape
            .record(crate::machine::ula::serial::TxEvent::Byte(0x2A));
        app.save_recording(&out);
        assert!(app.status.starts_with("Recording saved"), "{}", app.status);
        let back = TapeImage::from_uef(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(back.chunks, [crate::machine::tape::TapeChunk::Byte(0x2A)]);
        app.save_recording(&dir.join("no/such/folder/out.uef"));
        assert!(app.status.starts_with("Cannot save"), "{}", app.status);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_screenshot_is_written_as_a_png_of_the_doubled_picture() {
        let Some(mut app) = app() else { return };
        let dir = std::env::temp_dir().join(format!("electron-rs-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.save_screenshot_in(&dir);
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

#[cfg(test)]
mod debug_tests {
    use super::*;

    /// Draw the main panels and every debugger window once, headlessly.
    #[test]
    fn every_debugger_window_draws_with_the_machine_running_and_stopped() {
        let roms = PathBuf::from("roms");
        if !roms.join("os100.rom").exists() {
            return;
        }
        let mut app = ElectronApp::new(roms, Options::default());
        let ctx = egui::Context::default();
        let windows = &mut app.debug_windows;
        windows.show_cpu = true;
        windows.show_disassembly = true;
        windows.show_memory = true;
        windows.show_breakpoints = true;
        windows.show_console = true;
        windows.show_history = true;
        windows.show_hardware = true;
        for running in [true, false] {
            app.session.running = running;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let commands =
                    app.debug_windows
                        .show(ui.ctx(), &mut app.electron, &mut app.session);
                assert!(commands.is_empty(), "nothing was clicked");
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_breakpoint_stops_the_emulation_and_the_window_says_so() {
        let roms = PathBuf::from("roms");
        if !roms.join("os100.rom").exists() {
            return;
        }
        let mut app = ElectronApp::new(roms, Options::default());
        // A breakpoint where the CPU already is stops it before its first instruction.
        let pc = app.electron.cpu.regs.pc;
        app.electron.bus.debug.add_breakpoint(pc);
        app.run_emulation();
        std::thread::sleep(std::time::Duration::from_millis(30));
        app.run_emulation();
        assert!(!app.session.running, "stopped at the breakpoint");
        assert!(app.session.stop_message.is_some());
        let before = app.electron.bus.ticks;
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.run_emulation();
        assert_eq!(app.electron.bus.ticks, before, "and it stays stopped");
    }
}

/// Did the ROMs load? (Expansions are only fitted if they did.)
fn rom_error_free(app: &ElectronApp) -> bool {
    app.rom_error.is_none()
}

#[cfg(test)]
mod expansion_tests {
    use super::*;

    fn app_with(options: Options) -> Option<ElectronApp> {
        let roms = PathBuf::from("roms");
        roms.join("adfs.rom")
            .exists()
            .then(|| ElectronApp::new(roms, options))
    }

    #[test]
    fn the_plus_1_is_fitted_by_default_and_the_plus_3_on_request() {
        let Some(app) = app_with(Options::default()) else {
            return;
        };
        assert!(app.electron.bus.plus1.is_some());
        assert!(app.electron.bus.plus3.is_none());
        let Some(app) = app_with(Options {
            plus3: true,
            no_plus1: true,
            ..Options::default()
        }) else {
            return;
        };
        assert!(app.electron.bus.plus1.is_none());
        assert!(app.electron.bus.plus3.is_some());
    }

    #[test]
    fn the_plus_3_can_start_in_dfs_and_the_choice_is_remembered() {
        use crate::machine::expansion::{ADFS_LOW_ROM_SLOT, ADFS_ROM_SLOT};
        let Some(mut app) = app_with(Options {
            dfs: true,
            ..Options::default()
        }) else {
            return;
        };
        assert!(app.settings().dfs_first && app.settings().plus3);
        assert!(app.electron.memory_has_rom_for_tests(ADFS_LOW_ROM_SLOT));
        assert!(!app.electron.memory_has_rom_for_tests(ADFS_ROM_SLOT));
        app.dfs_first = false;
        app.set_plus3(true);
        assert!(app.electron.memory_has_rom_for_tests(ADFS_ROM_SLOT));
        assert!(!app.electron.memory_has_rom_for_tests(ADFS_LOW_ROM_SLOT));
        app.set_plus3(false);
        assert!(!app.electron.memory_has_rom_for_tests(ADFS_ROM_SLOT));
    }

    #[test]
    fn a_card_and_run_on_the_command_line_start_the_machine_and_type_for_you() {
        use crate::machine::mmb::{Mmb, READ_WRITE};
        let roms = PathBuf::from("roms");
        if !roms.join("eswmmfs.rom").exists() || !roms.join("adfs.rom").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("electron-rs-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("card.mmb");
        let mut mmb = Mmb::new();
        let mut disc = DiskImage::blank_80_track(1);
        disc.set_title("TEST");
        mmb.set_disc(0, "TEST ONE", &disc, READ_WRITE).unwrap();
        std::fs::write(&path, mmb.to_bytes()).unwrap();
        // A saved Plus 3 does not get in the way of a card.
        let saved = Settings {
            plus3: true,
            ..Settings::default()
        };
        let mut app = ElectronApp::with_settings(
            roms,
            Options {
                card: Some(path.clone()),
                run: Some("*DCAT\\n".into()),
                ..Options::default()
            },
            saved,
            false,
        );
        assert!(app.electron.bus.plus3.is_none(), "{}", app.status);
        assert!(app.electron.bus.mmc.is_some());
        assert_eq!(app.settings().card, Some(path));
        assert!(app.typist.busy());
        // Run it as the window would: the typist is looked at between frames.
        for _ in 0..1500 {
            app.typist
                .update(app.electron.bus.ticks, &mut app.electron.bus.keyboard);
            app.electron.run_frame();
        }
        let screen = app.electron.screen_string();
        assert!(
            screen.contains("1 disc") && screen.contains("TEST ONE"),
            "{screen}"
        );
        assert!(!app.typist.busy());
        // The card can be taken out again.
        app.remove_card();
        assert!(app.electron.bus.mmc.is_none() && app.settings().card.is_none());
        // A card that cannot be opened is reported, not fatal.
        app.set_card(std::path::Path::new("/no/such/card.mmb"));
        assert!(
            app.status.starts_with("Cannot fit the SD card"),
            "{}",
            app.status
        );
    }

    #[test]
    fn a_tape_on_the_command_line_beats_a_saved_plus_3() {
        let roms = PathBuf::from("roms");
        if !roms.join("adfs.rom").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("electron-rs-tape-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tape = dir.join("t.uef");
        std::fs::write(&tape, crate::machine::tape::TapeImage::default().to_uef()).unwrap();
        let saved = Settings {
            plus3: true,
            ..Settings::default()
        };
        let start = |options: Options| {
            ElectronApp::with_settings(roms.clone(), options, saved.clone(), false)
        };
        let app = start(Options {
            tape: Some(tape.clone()),
            ..Options::default()
        });
        assert!(app.electron.bus.plus3.is_none(), "a plain tape machine");
        assert!(app.status.contains("Plus 3 left off"), "{}", app.status);
        assert!(app.status.contains("Tape inserted"), "{}", app.status);
        // Asking for the Plus 3 (or a disc) keeps it.
        let app = start(Options {
            tape: Some(tape.clone()),
            plus3: true,
            ..Options::default()
        });
        assert!(app.electron.bus.plus3.is_some());
        // With no tape the saved setting applies.
        assert!(start(Options::default()).electron.bus.plus3.is_some());
        // And the saved copy is the machine as it started, so nothing is
        // rewritten just because of the command line.
        let app = start(Options {
            tape: Some(tape),
            ..Options::default()
        });
        assert_eq!(app.saved_settings, app.settings());
    }

    #[test]
    fn expansions_can_be_switched_on_and_off() {
        let Some(mut app) = app_with(Options::default()) else {
            return;
        };
        app.set_plus3(true);
        assert!(app.electron.bus.plus3.is_some());
        assert!(
            app.electron
                .memory_has_rom_for_tests(crate::machine::expansion::ADFS_ROM_SLOT)
        );
        app.set_plus3(false);
        assert!(app.electron.bus.plus3.is_none());
        assert!(
            !app.electron
                .memory_has_rom_for_tests(crate::machine::expansion::ADFS_ROM_SLOT)
        );
        app.set_plus1(false);
        assert!(app.electron.bus.plus1.is_none());
        // Missing ROMs are reported, not fatal.
        app.rom_dir = PathBuf::from("no/such/folder");
        app.set_plus1(true);
        assert!(
            app.status.starts_with("Cannot fit the Plus 1"),
            "{}",
            app.status
        );
        app.set_plus3(true);
        assert!(
            app.status.starts_with("Cannot fit the Plus 3"),
            "{}",
            app.status
        );
    }

    #[test]
    fn discs_are_inserted_saved_and_ejected() {
        let Some(mut app) = app_with(Options {
            plus3: true,
            ..Options::default()
        }) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("electron-rs-disc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let adf = dir.join("blank.adf");
        std::fs::write(&adf, vec![0u8; 40 * 16 * 256]).unwrap();
        app.insert_disk_file(0, &adf);
        assert_eq!(app.status, "Drive 0: blank.adf");
        assert!(app.electron.bus.plus3.as_ref().unwrap().drives[0].is_some());
        app.insert_disk_file(1, &dir.join("missing.adf"));
        assert!(app.status.starts_with("Cannot use"), "{}", app.status);
        let bad = dir.join("bad.txt");
        std::fs::write(&bad, b"hello").unwrap();
        app.insert_disk_file(0, &bad);
        assert!(
            app.status.contains("not a disc image") || app.status.contains("not a disk image"),
            "{}",
            app.status
        );
        let out = dir.join("out.adf");
        app.save_disk_file(0, &out);
        assert!(app.status.starts_with("Saved"), "{}", app.status);
        assert_eq!(std::fs::read(&out).unwrap().len(), 40 * 16 * 256);
        app.save_disk_file(1, &out);
        assert_eq!(app.status, "Drive 1 is empty");
        app.electron.eject_disk(0);
        app.save_disk_file(0, &out);
        assert_eq!(app.status, "Drive 0 is empty");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_arrow_keys_drive_the_joystick_when_asked() {
        let Some(mut app) = app_with(Options::default()) else {
            return;
        };
        app.joystick_keys = true;
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut output = ctx.run_ui(input, |_| {});
        output.textures_delta.clear();
        app.update_keyboard(&ctx);
        let stick = app.electron.bus.plus1.as_ref().unwrap().sticks[0];
        assert_eq!(stick.x, 127);
        assert!(
            !app.electron
                .bus
                .keyboard
                .is_down(crate::machine::keyboard::find_key("RIGHT").unwrap()),
            "the arrow did not also type"
        );
    }

    #[test]
    fn shift_and_the_one_key_type_a_bang_by_the_keys_position() {
        let Some(mut app) = app_with(Options::default()) else {
            return;
        };
        let ctx = egui::Context::default();
        // What the host sends for Shift+1: the key arrives as `!`, from the `1` position.
        let mut input = egui::RawInput::default();
        input
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        input.events.push(egui::Event::Key {
            key: Key::Exclamationmark,
            physical_key: Some(Key::Num1),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        });
        let mut output = ctx.run_ui(input, |_| {});
        output.textures_delta.clear();
        app.update_keyboard(&ctx);
        let kb = &app.electron.bus.keyboard;
        let down = |name: &str| kb.is_down(crate::machine::keyboard::find_key(name).unwrap());
        assert!(down("SHIFT") && down("1"));
        // Released: the next frame has nothing held.
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: Key::Exclamationmark,
            physical_key: Some(Key::Num1),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut output = ctx.run_ui(input, |_| {});
        output.textures_delta.clear();
        app.update_keyboard(&ctx);
        assert!(
            !app.electron
                .bus
                .keyboard
                .is_down(crate::machine::keyboard::find_key("1").unwrap())
        );
    }
}

#[cfg(test)]
mod polish_tests {
    use super::*;

    fn app() -> Option<ElectronApp> {
        let roms = PathBuf::from("roms");
        roms.join("adfs.rom")
            .exists()
            .then(|| ElectronApp::new(roms, Options::default()))
    }

    #[test]
    fn quick_save_and_load_bring_the_machine_back() {
        let Some(mut app) = app() else { return };
        app.quick_load();
        assert!(app.status.contains("Nothing quick saved"), "{}", app.status);
        app.electron.bus.memory.ram[0x2000] = 0x42;
        app.quick_save();
        assert_eq!(app.status, "Quick saved");
        app.electron.bus.memory.ram[0x2000] = 0x99;
        app.quick_load();
        assert_eq!(app.status, "Quick loaded");
        assert_eq!(app.electron.bus.memory.ram[0x2000], 0x42);
    }

    #[test]
    fn states_go_to_files_and_bad_ones_are_reported() {
        let Some(mut app) = app() else { return };
        let dir = std::env::temp_dir().join(format!("electron-rs-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.state");
        app.electron.bus.memory.ram[0x1234] = 7;
        app.save_state_file(&file);
        assert!(app.status.starts_with("State saved"), "{}", app.status);
        app.electron.bus.memory.ram[0x1234] = 8;
        app.load_state_file(&file);
        assert!(app.status.starts_with("State loaded"), "{}", app.status);
        assert_eq!(app.electron.bus.memory.ram[0x1234], 7);
        std::fs::write(&file, b"junk").unwrap();
        app.load_state_file(&file);
        assert!(
            app.status.starts_with("Cannot load the state"),
            "{}",
            app.status
        );
        app.load_state_file(&dir.join("missing"));
        assert!(app.status.starts_with("Cannot read"), "{}", app.status);
        app.save_state_file(&dir.join("no/such/folder/x"));
        assert!(app.status.starts_with("Cannot save"), "{}", app.status);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_settings_reflect_the_machine_and_apply_at_start() {
        let Some(mut app) = app() else { return };
        let s = app.settings();
        assert_eq!(s, Settings::default(), "a fresh app has the defaults");
        app.volume = 0.2;
        app.muted = true;
        app.set_plus3(true);
        let s = app.settings();
        assert!(s.plus1 && s.plus3 && s.muted && s.volume == 0.2);
        // Starting from those settings gives the same machine.
        let again =
            ElectronApp::with_settings(PathBuf::from("roms"), Options::default(), s.clone(), false);
        assert_eq!(again.settings(), s);
        // The command line wins: --no-plus1 beats a saved "plus1".
        let off = ElectronApp::with_settings(
            PathBuf::from("roms"),
            Options {
                no_plus1: true,
                ..Options::default()
            },
            Settings::default(),
            false,
        );
        assert!(!off.settings().plus1);
    }

    #[test]
    fn help_and_about_open_and_close() {
        let Some(mut app) = app() else { return };
        let ctx = egui::Context::default();
        app.help_open = true;
        app.about_open = true;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::Window::new("Help")
                .open(&mut app.help_open)
                .show(ui.ctx(), help_window::show_help);
            egui::Window::new("About")
                .open(&mut app.about_open)
                .show(ui.ctx(), help_window::show_about);
        });
        output.textures_delta.clear();
    }
}
