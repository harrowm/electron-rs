//! Save states: freeze the whole machine to a file and bring it back later.
//!
//! A snapshot holds everything that makes the machine *this* machine right
//! now: the CPU, all of RAM, the ULA (its registers, the beam and the
//! cassette engine), the keyboard, the Plus 1 and Plus 3 with the discs in
//! their drives. It deliberately leaves out the ROMs (they come from files and
//! never change), the debugger's breakpoints, the picture (which is redrawn
//! from the next field) and the tape deck (the tape is a file the user chose).
//!
//! The file is JSON, compressed with gzip: bulky for 32K of RAM but easy to
//! inspect, and compression takes most of the sting out. The WD1770 is saved
//! only as its drives and control register: it starts idle after a load.

use std::io::{Read, Write};
use std::path::Path;

use m6502::{Cpu, Nmos};
use serde::{Deserialize, Serialize};

use super::disk::DiskImage;
use super::electron::{DiscRoms, Electron};
use super::expansion::{ADFS_LOW_ROM_SLOT, ADFS_ROM_SLOT, DFS_ROM_SLOT, Plus1};
use super::keyboard::Keyboard;
use super::memory::RAM_SIZE;
use super::ula::Ula;

/// Bump this when the snapshot contents change in an incompatible way.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Plus3State {
    drives: [Option<DiskImage>; 2],
    control: u8,
    /// Which disc ROMs it carried, so the same ones can be fitted again.
    adfs: bool,
    dfs: bool,
    /// ADFS was fitted below the DFS (the machine starts in DFS).
    #[serde(default)]
    dfs_first: bool,
    /// The DFS ROM's workspace RAM (empty without the DFS ROM).
    #[serde(default)]
    dfs_workspace: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    cpu: Cpu<Nmos>,
    ram: Vec<u8>,
    ula: Ula,
    keyboard: Keyboard,
    ticks: u64,
    external_irq: bool,
    nmi_edge: bool,
    plus1: Option<Plus1>,
    plus3: Option<Plus3State>,
}

/// Freeze the machine into a gzipped JSON file's bytes.
pub fn save(electron: &Electron) -> Result<Vec<u8>, String> {
    let bus = &electron.bus;
    let snapshot = Snapshot {
        version: VERSION,
        cpu: electron.cpu.clone(),
        ram: bus.memory.ram.to_vec(),
        ula: bus.ula.clone(),
        keyboard: bus.keyboard.clone(),
        ticks: bus.ticks,
        external_irq: bus.external_irq,
        nmi_edge: bus.nmi_edge,
        plus1: bus.plus1.clone(),
        plus3: bus.plus3.as_ref().map(|p| Plus3State {
            drives: p.drives.clone(),
            control: p.control(),
            adfs: bus.memory.has_rom(ADFS_ROM_SLOT) || bus.memory.has_rom(ADFS_LOW_ROM_SLOT),
            dfs_first: bus.memory.has_rom(ADFS_LOW_ROM_SLOT),
            dfs: bus.memory.has_rom(DFS_ROM_SLOT),
            dfs_workspace: bus.memory.workspace_ram(DFS_ROM_SLOT).to_vec(),
        }),
    };
    let json = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&json).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())
}

/// Bring a saved machine back. `rom_dir` is where the Plus 1 and Plus 3 ROMs
/// are, in case the snapshot has expansions this machine has not fitted. If
/// anything is wrong the machine is left as it was.
pub fn load(electron: &mut Electron, bytes: &[u8], rom_dir: &Path) -> Result<(), String> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut json)
        .map_err(|e| format!("not a save state: {e}"))?;
    let snapshot: Snapshot =
        serde_json::from_slice(&json).map_err(|e| format!("not a save state: {e}"))?;
    if snapshot.version != VERSION {
        return Err(format!(
            "save state version {} is not supported (this is {VERSION})",
            snapshot.version
        ));
    }
    if snapshot.ram.len() != RAM_SIZE {
        return Err(format!(
            "save state has {} bytes of RAM, not {RAM_SIZE}",
            snapshot.ram.len()
        ));
    }
    // Check the ROMs the expansions need are there before changing anything.
    let mut needed = Vec::new();
    if snapshot.plus1.is_some() {
        needed.push("plus1.rom");
    }
    if let Some(p3) = &snapshot.plus3 {
        if p3.adfs {
            needed.push("adfs.rom");
        }
        if p3.dfs {
            needed.push("dfs.rom");
        }
    }
    for name in needed {
        if !rom_dir.join(name).is_file() {
            return Err(format!(
                "the save state needs {name}, which is not in {}",
                rom_dir.display()
            ));
        }
    }

    match &snapshot.plus1 {
        Some(_) => electron.fit_plus1(rom_dir).map_err(|e| e.to_string())?,
        None => electron.remove_plus1(),
    }
    match &snapshot.plus3 {
        Some(p3) => electron
            .fit_plus3(
                rom_dir,
                DiscRoms {
                    adfs: p3.adfs,
                    dfs: p3.dfs,
                    dfs_first: p3.dfs_first,
                },
            )
            .map_err(|e| e.to_string())?,
        None => electron.remove_plus3(),
    }

    let bus = &mut electron.bus;
    bus.memory.ram.copy_from_slice(&snapshot.ram);
    bus.ula = snapshot.ula;
    bus.keyboard = snapshot.keyboard;
    bus.ticks = snapshot.ticks;
    bus.external_irq = snapshot.external_irq;
    bus.nmi_edge = snapshot.nmi_edge;
    bus.plus1 = snapshot.plus1;
    if let (Some(p3), Some(state)) = (bus.plus3.as_mut(), snapshot.plus3) {
        p3.drives = state.drives;
        bus.memory
            .restore_workspace_ram(DFS_ROM_SLOT, &state.dfs_workspace);
        p3.reset();
        p3.restore_control(state.control);
    }
    electron.cpu = snapshot.cpu;
    Ok(())
}
