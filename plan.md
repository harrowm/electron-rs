# electron-rs: an Acorn Electron emulator in Rust: Plan

A cycle-accurate emulator of the Acorn Electron (1983), built the way `atom-rs` was: all Rust, the CPU
from the `m6502` crate, every module documented with the hardware it models, and a test suite that
is part of the design rather than an afterthought.

This plan was written **before any code**. It pulls together what the sources say (section 2), turns
that into an architecture (sections 3 to 5), a test strategy (section 6) and milestones with gates
(section 7), and lists what is still unknown or needs a decision (sections 8 and 9).

## 1. Requirements (as understood)

| # | Requirement | Notes |
|---|-------------|-------|
| R1 | Acorn Electron emulator in Rust, standard tooling | `cargo fmt`, `clippy -D warnings`, `cargo test`; edition 2024 |
| R2 | CPU is the `m6502` crate (crates.io, local copy at `/Users/malcolm/m6502`) | NMOS 6502 (`Cpu<Nmos>`). The Electron has a Synertek SY6502A. No CPU code lives here |
| R3 | Cycle-accurate, including the ULA's contention with the CPU | This is *the* hard part of the Electron (section 4) |
| R4 | Same patterns as atom-rs: bus-driven clock, chips as small modules, headless-testable logic, debugger, save states, coverage floors, CI | See section 5 for what is reused |
| R5 | Model the ULA from primary-ish sources, not just from another emulator | Reverse-engineered VHDL and real-hardware captures exist (section 2) |
| R6 | Real ROMs boot to the BASIC prompt in a headless test, and real software runs | Same bar as atom-rs M3 and `tests/software.rs` |
| R7 | Readable code: small functions, comments on the *why*, a doc comment per module | |

**Scope for a first release (decided):** the Electron (32K RAM, OS 1.00, BASIC II), keyboard, video
modes 0-6, sound, cassette (UEF/CSW), debugger, save states, **and the Plus 1 (cartridge slots,
ADC joystick, printer port) and Plus 3 (WD1770 floppy, ADFS/DFS, SSD/DSD/ADF images) from day one**.
The Plus 1 and 3 are designed in from M2 (address map, I/O decode, ROM slots), not bolted on after.
**Later, optional:** Master RAM Board, turbo board, sideways RAM, ElkSD/MMFS, CSS sound.

## 2. Sources, and what each one is good for

I read these (clones and downloads are in this session's scratchpad, not in the repo).

| Source | What it gives us | Trust |
|---|---|---|
| **atom-rs** (`/Users/malcolm/atom-rs`) | Architecture, test patterns, debugger, WD1770, tape, UI shell, CI, coverage floors | Ours; battle-tested |
| **m6502** (`/Users/malcolm/m6502`) | The CPU. One `Bus::read`/`write` per cycle; `read_opcode` (SYNC), `rdy`/`stalled`, `irq_asserted`, `take_nmi_edge`; `serde`; passes SingleStepTests, Dormann, Clark | Ours; validated |
| **hoglet67/ElectronFpga** `src/common/ElectronULA.vhd` (1,593 lines; GPL-3.0) | A cycle-level model of the whole ULA, by David Banks, reverse-engineered and checked against real machines: clock-enable/contention logic, line and frame counters, IRQ positions, screen address generator, palette, tape serialiser, sound divider | **Best single source**; TomHarte/CLK's `Video.cpp` says it is a transcription of it (via the JamSoft ULA) |
| **hoglet67/ElectronFpga** `timings/` | **Real-hardware logic-analyser captures** of csync, IRQ and blue from a Ferranti ULA and a Synertek ULA, modes 4 and 6, plus `analyze.c`. 8 raw `.bin` files (4 MB each) and their logs | **Ground truth** for frame and IRQ timing |
| **hoglet67/ElectronFpga** `roms/` | `os100.rom`, `Basic2.rom`, `mmfs_swram.rom`, a blank ROM | Where the ROMs come from (we commit them; see section 9) |
| **stardot/elkulator** (Sarah Walker's emulator) | The famous one. `ula.c` (1,108 lines): registers, palette, per-8-pixel video loop, `waitforramsync()` contention; `mem.c`: the complete memory map including Plus 1 (`FC70` ADC, `FC72` status, `FC60-6F` serial) and Plus 3 (`FCC0-C7`), JIM paging; `1770.c`; keyboard matrix; MRB and turbo | Widely used, "runs all games AFAIK"; **simplified in places** (e.g. no 1 MHz stretch for I/O) |
| **Thomas Harte's ElectrEm notes** (mdfs.net, `Techinfo.htm`) | Register-by-register behaviour: the screen-start-address-0 quirk, FE05 paging rule, keyboard-address OR-ing, mode 7 behaves as mode 4, tape shift direction, Plus 3 at FCC4-7 | Self-described "not gospel", but corroborated by the VHDL |
| **Boddie ULA notes** (`The Acorn Electron ULA.txt`, from `hg.boddie.org.uk/ULA`, read via the huininga.nl mirror) | Prose on contention, RAM access pattern (RAS/CAS at 16 MHz), video timing arithmetic (1024 sixteen-MHz ticks per 64 us line), keyboard/ROM paging | Good explanations; the "enhancement" half is speculation to skip |
| **MAME** `src/mame/acorn/electron_ula.cpp` (BSD-3) | A second, independent, simpler ULA model; notes that the Issue 4 ULA returns OS ROM data on unmapped ULA reads where Issue 6 returns `FE` | Cross-check |
| **TomHarte/CLK** `Machines/Acorn/Electron` (MIT) | `Video.cpp` is explicitly a transcription of the VHDL into sequential code, which is exactly the shape we need; `run_for_access()` is a neat contention hook (`run_until_ram_slot`, `run_until_io_slot`) | Cross-check, and a model for structure |
| **Acorn Advanced User Guide (AUG)** and **Service Manual** | The official documents. Ch. 13-15 cover the hardware | Not read directly in this session (only quoted by the sources above): **to do** in M1 (links: `rigpix.com/vcomp/acorn_electron_advanced_manual.pdf`, `acorn.chriswhy.co.uk/docs/Acorn/Manuals/Acorn_ElectronSM.pdf`, stardot AUG Issue 3 thread `t=23193`) |
| **tom-seddon/electron_os_disassembly** | Commented OS 1.00 source, for debugging against | Reference |
| **Atomulator** (hoglet67) | Already our reference for the Atom; its 1770 code descends from Elkulator's | Reused via atom-rs |

Not found: any public cycle-exact *test ROM* suite for the Electron (searched; nothing). That is why
section 6 leans on **co-simulating the VHDL** and **the real-hardware captures** instead.

## 3. What is different from the Atom (and why the architecture changes)

| | Atom (atom-rs) | Electron |
|---|---|---|
| Clock | 1 MHz, constant | CPU runs at **2 MHz or 1 MHz or is stopped**, decided access by access by the ULA |
| Video | 6847, 64 cycles per line, 262 lines (NTSC) | **ULA**, 128 two-MHz ticks per 64 us line, **312/313 lines** (625-line interlaced pair), PAL only, 50 Hz |
| Video RAM | Separate region at `8000`, snow only an approximation | **Main RAM is the video RAM**: the ULA reads screen bytes from the same 32K the CPU uses, so the CPU *must* be held off |
| Chips | 8255, 6522, 6847, 8271 as separate chips | One ULA does video, sound, tape, keyboard scan, ROM paging, interrupts. Only the CPU, RAM and ROMs are separate |
| Memory | RAM + ROMs + chip pages | 32K RAM (4 x 4164-class DRAM, 4 bits x 2 cycles), OS ROM at `C000`, 16 sideways ROM slots paged by `FE05`, I/O pages FRED/JIM/SHEILA (`FC/FD/FE`) |
| Keyboard | 8255 matrix | Matrix read **through the address bus** (the low address bits select rows) while ROM slot 8 or 9 is paged in |
| Interrupts | 6522 timers, 6847 FS | Five ULA sources (display end, 50 Hz RTC, tx empty, rx full, high tone) on one status/enable register |
| Colour | 6847 fixed palette | 16 logical colours through an 8-register palette to 8 RGB colours |
| Expansion | AtoMMC, RAMROM, SID, 8271/1770 | Plus 1 (cartridges, ADC, printer), Plus 3 (1770), and many third-party boards |

The consequence is the one design decision that matters most: **the machine's time base is not the
CPU's cycle count**. In atom-rs `Bus::read` ticks the other chips by exactly one cycle. Here the
ULA decides how long each access takes, so `Bus::read` must advance machine time by a variable
number of ticks, and `cpu.cycles` stops being the clock.

## 4. The timing model (the core of the project)

### 4.1 Time base

* **One tick = one cycle of the 2 MHz clock (500 ns) = 8 ULA pixel clocks (16 MHz).**
* One scanline = **128 ticks** (64 us). A field is 312 or 313 lines (alternating, so the pair is the
  625-line frame; average field = 40,000 ticks = exactly 50 Hz). Confirmed by the real captures:
  `frame length: 640000 (625 lines)` in 16 MHz units.
* Counters in the ULA advance **one tick at a time**, drawing 8 pixels per tick (as Elkulator does).
  This is coarser than the VHDL (which steps the 16 MHz clock) but not observable from the CPU,
  because mode, palette and screen-address writes can only land on a CPU cycle boundary, which is a
  2 MHz tick. **Spike to confirm** (M1): compare against the VHDL at tick granularity.
* The machine owns a `ticks: u64` clock. `1 MHz phase = ticks & 1`.

### 4.2 Access cost: the "clock stretch" function

Every `Bus::read` and `Bus::write` calls one pure function and then advances the machine by the
result:

```rust
/// How many 2 MHz ticks the CPU's access takes, given what is being accessed
/// and what the ULA is doing right now.
fn access_cost(kind: AccessKind, ula: &UlaPhase) -> u32
```

with `AccessKind` = `Rom` (OS, paged ROM and its sideways RAM), `Ram` (below `8000`), `Io`
(`FC00-FEFF`, and the keyboard when paged). Rules, from the VHDL (`clk_gen1`, turbo "01" mode),
Elkulator (`waitforramsync`) and ElectrEm:

1. **ROM**: always a full 2 MHz cycle: **1 tick**, never delayed.
2. **RAM**: the access can only complete on a **1 MHz boundary** (the ULA interleaves its own RAM
   fetches). So it costs 1 or 2 ticks depending on `ticks & 1`: on average 1.5. (Boddie: "the CPU
   will only ever be able to access RAM via the ULA at 1 MHz".)
3. **RAM during active display in modes 0-3** (80 bytes per line): the ULA needs *every* RAM slot, so
   the CPU is **stopped until the display window ends**. The window is 640 pixels = **80 of the 128
   ticks** per line ("the middle 5/8ths", ElectrEm; `h_active = 640`, VHDL). Modes 4-6 (40 bytes per
   line) get a free slot every other tick, so rule 2 alone applies. This is the `contention <= not
   mode_40` line in the VHDL.
4. **I/O** (`FC00-FEFF`) and the keyboard region: **1 MHz** access (VHDL `io_access`, `LimitIOSpeed`).
   Note the sources disagree: the AUG (as quoted by ElectrEm) says the ULA registers are 2 MHz,
   Elkulator does not stretch I/O at all, the VHDL stretches it to 1 MHz. See 8.1; the model takes
   this as a setting (`IoSpeed`) so a test can pin whichever the real hardware proves.
5. No contention outside the active lines (vertical blanking, borders) beyond rule 2.
6. Turbo boards and the Master RAM Board shadow-RAM change these rules for part of the map. Leave a
   seam for it (a `Region -> AccessKind` table in `memory.rs`), implement later.

`access_cost` is a pure function of `(kind, tick-in-line, line-is-active, mode_40, ticks parity)`,
which makes it table-testable exactly the way atom-rs tests the 6522 timers.

### 4.3 How it plugs into m6502

```
ElectronBus (impl m6502::Bus)
  read(addr):   cost = access_cost(...); self.advance(cost); self.fetch(addr)
  write(addr,v): cost = access_cost(...); self.advance(cost); self.store(addr, v)
  read_opcode(addr)  // SYNC: debugger trace, fast-tape hook
  irq_asserted()  -> ula.irq_line()          // level, polled between instructions
  take_nmi_edge() -> external NMI (Plus 3 / expansion)
```

`advance(n)` steps the ULA `n` ticks: video counters, display fetch, the 50 Hz and display
interrupts, the sound divider, the tape serialiser, and the 1770 (at its own ratio). The wait is
done **inside** `read`/`write`; we do *not* use m6502's `rdy`/`stalled` for it. Reason: on a real
Electron the ULA stops the CPU's *clock*, so the stretched cycle is one CPU cycle that took longer,
not extra cycles. Using `rdy` would make `cpu.cycles` count stall time (it does on a 6510/Atari,
where RDY is a real pin). Keep `rdy` for later, for DMA-style expansions.

The CPU is interrupted only between instructions (m6502's contract), which matches the VHDL's
once-per-instruction IRQ sampling closely enough; M1 tests the edge cases (IRQ asserted during a
stretched cycle, CLI/SEI delay) with the real OS's interrupt handler.

### 4.4 Video, interrupts and the register file

Everything below comes from the VHDL, cross-checked against the captures.

* **Registers** (SHEILA `FE00-FEFF`, decoded on the low nibble; the top nibble is ignored):
  `FE00` ISR (read) / IER (write); `FE02/03` screen start (bits 14..6, 64-byte resolution);
  `FE04` tape shift register; `FE05` interrupt clear + ROM paging; `FE06` counter (sound/tape
  divider); `FE07` misc (bits 1-2 comms mode: 00 tape in, 01 sound, 10 tape out; bits 3-5 display
  mode; bit 6 motor; bit 7 caps LED); `FE08-FE0F` palette. Reads of write-only registers return the
  byte underneath (ROM or open bus; Issue 4 and Issue 6 ULAs differ here, a `UlaRevision` setting).
* **Modes** (display mode in `FE07` bits 3-5): 0 (640x256, 2 colours, 80 B/line, `3000`), 1 (320x256,
  4), 2 (160x256, 16), 3 (80-col text, 25 rows of 10 lines, `4000`), 4 (320x256, 2, `5800`), 5
  (160x256, 4), 6 (40-col text, `6000`); **mode 7 selects mode 4** (the OS fakes teletext in software).
  Mode changes take effect at the next scanline.
* **Screen address generator**: latched from `FE02/03` at the start of the frame (writes mid-frame
  apply next frame); address 0 is replaced by the mode's minimum (`3000/4000/5800/6000`); the counter
  wraps back to that minimum (ElectrEm quirk, to verify against the VHDL); text modes count 10 lines
  per character row, graphics 8.
* **Interrupts** (from the captures, both ULA revisions agree to within 62.5 ns):
  * **RTC**: line **99** (0-based, first picture line = 0), 50 Hz.
  * **Display end**: line **256** in graphics modes, **250** in text modes (3 and 6), on the hsync.
  * VSync has no interrupt (ElectrEm: "VSYNC is not signalled in any way").
  * Power-on bit (ISR bit 1) is set at reset and cleared by the first ISR read; IRQ clear is via
    `FE05` bits 4-6.
* **Palette**: `FE08-FE0F` hold inverted bit-fields for 16 logical colours; the VHDL's lookup table
  (the 16 `when "0000"..."1111"` arms) and Elkulator's `writeula` agree and become a table-driven
  test (every register value x every logical colour).
* **Frame output**: 640x256 picture plus the border and blanking, drawn **tick by tick** so mid-frame
  palette or mode changes work (raster effects are common in Electron games).
* **Sound**: one-bit square wave, frequency 1 MHz / (16 x (S+1)) from `FE06`, on/off by comms mode;
  counter values 0 and 1 are inaudible and act as a DC speaker toggle (games sample with it).
* **Tape**: 1200 baud, start bit + 8 data bits + stop bit; `0` is one cycle of 1200 Hz, `1` is two
  cycles of 2400 Hz. FE04 shifts bit 7 towards bit 0 on input (ElectrEm: opposite to the AUG).
  Quirk worth a test: entering tape-out mode fires the Rx-full interrupt (Southern Belle depends on it).

## 5. Architecture

A single Cargo crate (library plus binary), like atom-rs. There is **no `cpu` module**: the CPU is
`m6502`. Layout:

```
electron-rs/
├── Cargo.toml                 # m6502 = { version = "0.1", features = ["serde"] }, eframe, cpal, ...
├── plan.md  README.md  LICENSE
├── coverage-floors.txt  rustfmt.toml (max_width = 100)  badges/
├── scripts/                   # fetch_tests.sh, check_coverage.sh, make_badge.sh, make_games.sh
├── roms/                      # OS 1.00, BASIC II, Plus 1, ADFS, DFS (committed; see section 9)
├── testdata/                  # git-ignored: captures, golden VHDL traces, software, disks
├── .github/workflows/         # ci.yml (lint, test, coverage), release.yml
├── src/
│   ├── main.rs  lib.rs  cli.rs
│   ├── machine/
│   │   ├── electron.rs        # `Electron` (CPU + bus), `Machine` kinds, run_frame
│   │   ├── bus.rs             # `ElectronBus`: impl m6502::Bus; the access-cost hook
│   │   ├── timing.rs          # `access_cost`, tick/line/frame constants (pure, no state)
│   │   ├── memory.rs          # RAM, ROM slots, address decode (`Region`), sideways RAM
│   │   ├── ula/
│   │   │   ├── mod.rs         # the register file + `Ula::tick()`
│   │   │   ├── video.rs       # h/v counters, field alternation, sync and IRQ positions
│   │   │   ├── display.rs     # address generator and 8-pixel-per-tick pixel output
│   │   │   ├── palette.rs     # FE08-FE0F decode, colour table
│   │   │   ├── interrupts.rs  # ISR/IER/clear, RTC, display end, power-on bit
│   │   │   ├── sound.rs       # counter divider + `Sampler` (from atom-rs)
│   │   │   └── tape_io.rs     # FE04 shift register, 1200 baud, motor, comms mode
│   │   ├── keyboard.rs        # 14x4 matrix, address-bus decode (OR of selected rows)
│   │   ├── framebuffer.rs     # palette-indexed picture, border, blanking, PNG/RGBA
│   │   ├── tape/              # uef.rs csw.rs (ported), catalogue, fast-tape hook
│   │   ├── disk.rs  fdc1770.rs  adfs.rs   # ported 1770; SSD/DSD/ADF images
│   │   ├── plus1.rs           # cartridge slots, ADC at FC70, printer, FC72 status
│   │   ├── debug.rs  debug_session.rs  debug_console.rs  condition.rs   # ported
│   │   ├── snapshot.rs  typist.rs  autoplay.rs                           # ported / adapted
│   └── ui/                    # eframe app, cpal audio, keymap, settings, screenshot, help (ported)
└── tests/                     # see section 6
```

### Reused from atom-rs (copy, then adapt)

| atom-rs | Reuse | Change |
|---|---|---|
| `machine/debug*.rs`, `condition.rs` | Breakpoints, watchpoints, conditions, history, step over/out, console, `DebugSession` | Per-instruction stepping stays. Add ULA state window |
| `machine/fdc1770.rs`, `disk.rs` | The WD1770 (already derived from Elkulator's) and disk images | Plus 3 register map `FCC0-C7`, interrupt wiring (the 1770's IRQ is *not* connected on a Plus 3), ADFS/DFS ROMs |
| `machine/tape.rs`, `csw.rs` | UEF/CSW chunk decoding, catalogue, recorder | **1200 baud / 2400 Hz** rather than 300 baud; same container formats |
| `machine/snapshot.rs` | Gzipped-JSON save states with a version number | New fields; ULA registers and counters |
| `machine/typist.rs`, `autoplay.rs` | Scripted keys by frame count, press-play detection | Different prompt strings |
| `machine/sound.rs` | Box-average sampler | One-bit speaker only |
| `ui/*` | eframe shell, cpal audio with DC blocker, key-map table, settings JSON, screenshot, help | Display is 640x256 with border; PAL 50 Hz pacing |
| `scripts/`, CI, coverage floors, badges, `tests/common` | Whole pattern | Rename |
| `tests/robustness.rs` | Fuzz every parser | New parsers |

**Decision for 8.4:** copy now, extract a shared `acorn-common` crate later once both emulators have
stabilised. A shared crate on day one would slow the first month for no benefit.

### Things deliberately not carried over

PAL/NTSC `Standard` (the Electron is PAL only), the 6847, 8255, 6522, 8271, AtoMMC, SDDOS, RAMROM,
SID and the software-archive downloader (there is an Electron equivalent in the stardot "Stairway to
Hell" archive; park it as a possible later feature).

## 6. Test strategy

atom-rs's best habit: **independent oracles, not the author's own idea of the hardware**. The CPU
gets SingleStepTests and Dormann; the video chip gets datasheet figures; software gets real games.
The Electron equivalents:

| Layer | Oracle | What it proves | Where |
|---|---|---|---|
| CPU | `m6502`'s own suites | Nothing to re-test. We test only the **bus contract**: one access per cycle, SYNC for opcode fetch, IRQ/NMI polling | `tests/cpu_bus.rs` |
| Timing function | Table tests from the VHDL clock-enable logic and Elkulator's `waitforramsync` | `access_cost` for every (kind x phase x mode x line position); the 80-of-128 window; average 1.5 for RAM | `src/machine/timing.rs` unit tests |
| **Frame and IRQ timing** | **Real-hardware captures** (`timings/` in ElectronFpga: Ferranti and Synertek ULAs, modes 4 and 6) | Field length 312/313 lines, RTC at line 99, display IRQ at 256 (graphics) / 250 (text), both revisions within one 16 MHz tick. A test script converts the captures with the logic of `analyze.c` and compares | `tests/hardware_timing.rs` (data in `testdata/`) |
| **ULA, cycle for cycle** | **Co-simulation of `ElectronULA.vhd` under GHDL** (`ghdl` is already installed in `~/oss-cad-suite/bin`; not yet tried on this design) | A bus trace (addresses, R/W, data) with random mode, palette and screen-start writes is run through both the VHDL and our `Ula`; compare `cpu_clken` pattern, IRQ, vsync/hsync and RGB per tick. This is the Electron's SingleStepTests | `tests/vhdl_cosim.rs` + `scripts/gen_ula_traces.sh`; **M1 spike decides feasibility** (the entity pulls in `RAM_32K_DualPort`; Xilinx/Altera clock muxes are generics) |
| Registers | AUG and ElectrEm tables | Every documented bit of FE00-FE0F; known quirks (start address 0, FE05 paging rule 8-11, mode 7 = mode 4, power-on bit, tape-out Rx-full) | `tests/ula_registers.rs` |
| Pixels | Golden images per mode | Each of modes 0-6 pixel by pixel from a RAM image, palette, mid-frame mode/palette change, hardware scroll, border | `tests/video_modes.rs` |
| Keyboard | AUG matrix | Every key reads back at the right row/bit; multiple selected rows OR together | `tests/keyboard.rs` |
| Boot | **Real ROMs** | Reset to the BASIC banner; a typed `PRINT 6*7` appears on screen; `*TAPE`, `MODE n` | `tests/boot.rs` with a `screen_text()` helper that reads mode 3/6 cells using the OS font (the Electron has no text-RAM to peek at, unlike the Atom's video RAM) |
| Interrupts and tape | Real OS save/load | `SAVE` then wipe then `LOAD` round trip through the ULA's FE04 serialiser (as atom-rs did with its tape) | `tests/tape.rs` |
| Software | Real games from the archive | Starting titles, e.g. a mode-1 game with raster effects, a game that switches speed-sensitive code, Elite, Repton; screenshots compared by coarse hash and "not blank" | `tests/software.rs` (data downloaded by `scripts/`; `REQUIRE_TEST_DATA=1` in CI) |
| Debugger, snapshot | Behavioural | Same suites as atom-rs; a restored machine runs identically (**including the ULA's phase**) | `tests/debugger.rs`, `snapshot.rs` |
| Robustness | Damaged and random input | UEF, CSW, SSD/DSD/ADF, snapshots, command box and conditions never panic (`FUZZ_SCALE`) | `tests/robustness.rs` |
| Mutation | `cargo mutants --in-place` over `ula/` and `timing.rs` | Tests really bite; found survivors in atom-rs's parsers | manual, recorded in this plan |

Process, as in atom-rs: tests that need data call `skipped()` unless `REQUIRE_TEST_DATA` is set (CI sets it);
coverage is measured with `cargo llvm-cov`, per-module floors live in `coverage-floors.txt` and only go
up (`scripts/check_coverage.sh --raise`); test-count and coverage badges are committed by CI; `cargo
test` is optimised (`[profile.test] opt-level = 3`).

## 7. Milestones

Each ends with `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` clean.

| M | Deliverable | Gate |
|---|---|---|
| **M0 Setup** | `cargo init`, deps (m6502 from crates.io), `rustfmt.toml`, scripts, CI skeleton, licence, ROMs fetched, `tests/common` | CI green on an empty crate |
| **M1 Timing spike** (read the AUG and Service Manual here) | `timing.rs`, the line/frame/field counters, RTC and display interrupts; a headless bus running the real OS to its first VBL-wait; the capture test; **try GHDL co-sim** and write down whether it works | IRQ positions match both real captures; decide GHDL go/no-go; `IoSpeed` question (8.1) answered or parameterised |
| **M2 Headless Electron** | `memory.rs` (with the Plus 1/3 I/O decode and ROM slots 12-15 stubbed in), ULA registers and interrupts, keyboard matrix, ROM paging; real OS + BASIC boot to the prompt; `screen_text()` | `tests/boot.rs`: banner and a computed `PRINT` |
| **M3 Video** | All modes 0-6, palette, border/blanking, mid-frame changes, hardware scroll, `Framebuffer` | Golden images for every mode; (if go) VHDL co-sim of the pixel stream |
| **M4 Front end** | eframe window, 50 Hz paced run loop (2 MHz average), keymap, pause/reset/speed, menus | Smoke test; window verified by hand |
| **M5 Sound and tape** | cpal output, speaker toggling, UEF/CSW, FE04 serialiser, motor, catalogue window, fast-tape via `read_opcode` | `SAVE`/`LOAD` round trip; real tape from the archive loads |
| **M6 Debugger** | Port atom-rs windows and console; add a ULA window (registers, counters, palette) | Same debugger tests as atom-rs; breakpoint inside the OS |
| **M7 Plus 1 and Plus 3** (address map and ROM slots already in place from M2) | Cartridge slots, ADC, printer, `FC72`; 1770 at `FCC4-C7`, drive control `FCC0`, ADFS and DFS, SSD/DSD/ADF | `*CAT`/`*LOAD`/`*SAVE` on both; joystick game reads the ADC |
| **M8 Polish** | Save states, settings, screenshot, help/about, keymap window, CLI start-up options | Parity with atom-rs's polish list |
| **M9 Releases** | Release workflow for six targets, README with screenshots | Download and run on each OS |
| **Later** | Turbo board, MRB, sideways RAM, ElkSD/MMFS, CSS sound, joystick interfaces, MODE 7 expansion | |

Order rationale: M1 comes before any UI because nothing else in the project is as likely to turn out
to be wrong, and every later test depends on it.

## 8. Risks and open questions

1. **Does the CPU clock stretch I/O, and by how much?** The AUG (via ElectrEm) says the ULA registers
   are accessed at 2 MHz; Elkulator does not stretch them; the VHDL makes `FC00-FEFF` and the keyboard
   1 MHz. This changes the cycle count of every I/O access and so every timing-sensitive game. Approach:
   `IoSpeed` setting, resolved by the GHDL co-sim and, if possible, by real-machine measurements from the
   stardot "Electron memory contention" thread (found referenced by the Boddie notes; not yet read).
2. **Granularity.** 2 MHz ticks (8 pixels) are assumed enough. If the VHDL co-sim shows a difference
   at 16 MHz that software can observe, drop to 16 MHz ticks, at an 8x cost in the video loop.
3. **NMI and the ULA.** The AUG says `FE05` bit 7 must be set after an NMI to restore normal ULA
   memory access. Neither the VHDL (the `NMI_n` port is unused), Elkulator, nor CLK (`// TODO: NMI`)
   models any such behaviour. Probably a no-op for emulation; confirm and document.
4. **Two ULA revisions.** Ferranti and Synertek parts differ slightly (captures differ by one 16 MHz
   tick; unmapped-read behaviour differs between Issue 4 and 6). Default to one, offer a setting only if
   a real game needs it.
5. **Interlace.** The real signal alternates 312/313 lines; the display will be shown progressive. The
   field parity can still affect the RTC IRQ's tick position; the captures show it (`line 99` at
   101360 vs 421360 sixteen-MHz units: 320,000 apart, i.e. exactly one field).
6. **Video performance.** Drawing 8 pixels per tick at 2 M ticks per second must not regress the
   run speed; atom-rs's bench harness (`examples/bench`) comes along. Budget: at least 20x real time.
7. **`m6502` limits.** No half-cycle (PHI1/PHI2) model and `cpu.cycles` is not the clock. Both are fine
   here. If a test needs mid-cycle accuracy we will raise it upstream, not work around it locally.
8. **Test data availability.** The VHDL sim, the captures and the games must be fetchable by script
   (like `fetch_tests.sh`); `testdata/` stays out of git.

## 9. Decisions

Settled:

1. **Licence: GPL-3.0-or-later** (the best ULA reference, ElectronFpga, is GPL-3.0). Check Elkulator's
   `COPYING` before copying any of its code; MAME (BSD-3) and CLK (MIT) are compatible.
2. **ROMs are committed in `roms/`**, as in atom-rs: they are old Acorn ROMs, and `os100.rom` and
   `Basic2.rom` come unchanged from the ElectronFpga repository, which has distributed them for years.
   The README gets a "The ROMs" section like atom-rs's: the files are not covered by the project
   licence and are not the author's work, are copyright Acorn Computers (and the other authors of
   the Plus 1, ADFS and DFS ROMs), are copied unchanged from a named repository, are there because
   the emulator cannot start without them, and **anyone who holds the rights and objects can open an
   issue and the file will be removed**. Record each ROM's source repository and SHA-256 in that section.
3. **Scope:** Plus 1 and Plus 3 are in the first release (section 1).
4. **Shared code:** copy and adapt from atom-rs now; extract an `acorn-common` crate later.
5. **Name and repo:** `electron-rs`, GitHub repo of the same name.
6. **GHDL co-simulation:** yes, attempted in M1; committed traces keep ordinary CI free of GHDL.

Still open: the questions in section 8 (I/O speed above all), which M1 is designed to answer.

## 10. Next step

Start M0 and M1 together: create the crate, then build `timing.rs` and the video counters against the
real captures and the VHDL before any other chip, because everything else depends on them.

---

# Progress log and decisions

Written as the work is done, newest last. Each phase is one commit.

## M0: setup (done)

* Crate `electron-rs` 0.1.0, edition 2024, GPL-3.0-or-later (`LICENSE` is the FSF text). Same
  `rustfmt.toml`, `.gitignore`, test profile (`opt-level = 3`) and dev profile as atom-rs. Dependencies
  are added when first needed (only `m6502` and `serde` now), so early builds stay fast.
* **Branch is `main`**; CI triggers on `main` (atom-rs used `master`).
* ROMs: `roms/os100.rom` and `roms/basic2.rom`, unchanged from ElectronFpga, with `roms/SHA256SUMS`,
  `scripts/fetch_roms.sh` to re-check them, and the README ROM notice (decision 2 of section 9).
  Sanity test in `tests/roms.rs`. The Plus 1, ADFS and DFS ROMs are not here yet (M7).
* Scripts copied from atom-rs: `check_coverage.sh`, `make_badge.sh`. New: `fetch_testdata.sh`
  (downloads the real-hardware capture logs only; the 4 MB `.bin` files are not needed because the logs
  are `analyze.c`'s own output).
* CI (`.github/workflows/ci.yml`): lint, test, coverage jobs as in atom-rs. The sound-library install
  step is removed until the UI needs it. `coverage-floors.txt` is created when there is code to cover.
* `tests/common/mod.rs`: `skipped()` and `testdata()` with the `REQUIRE_TEST_DATA` rule.

## M1: timing spike (done)

**Result: the timing model matches both the real hardware and the VHDL design, and the GHDL
co-simulation works.** Gate met except "run the real OS to its first VBL-wait", which moves to M2
(it needs the memory map). Commit: M1.

What exists:

* `machine/timing.rs`: `access_cost(kind, start_tick, contended)`. Rules, as derived from the VHDL:
  ROM = 1 tick; RAM and I/O = 2 ticks when the cycle starts on a 1 MHz boundary (even tick), 3 when it
  does not; RAM is additionally held while the ULA reads the screen in modes 0-3, until tick 82 of the
  line (the check happens once per 1 MHz cycle, on odd ticks 1 to 79 are held, 81 passes).
  *Correction to section 4.2 of this plan:* RAM costs 2 or 3 ticks, not 1 or 2: the access completes
  on the 1 MHz boundary, so a 2 MHz cycle is lost only when the access starts off the boundary.
* `machine/ula/video.rs`: `Raster` (tick, line, field, row_line), `DisplayMode`, `RasterEvents` (RTC,
  display end, new line, new field), `Raster::contended`/`contended_after`.
* `machine/ula/interrupts.rs`: the five sources, status/enable/clear semantics, power-on bit.
* **`tests/hardware_timing.rs`** (real captures, Ferranti and Synertek ULAs, modes 4 and 6): the gaps
  between RTC and display-end interrupts match to within 8 sixteenth-microseconds (one tick), which
  is tight enough to tell tick 96 from tick 98 (verified by mutation).
* **`tests/vhdl_cosim.rs`** (the Electron's SingleStepTests): 114,007 scripted bus accesses through all
  seven modes, over whole fields in modes 0-3; every completion time equals the VHDL's, cycle for
  cycle. Mutating the display window (80 to 78 ticks), the blank character-row lines, the text-mode
  picture height, or the field alternation each makes it fail. Goldens are committed gzipped
  (`tests/golden/ula_clken.{script,log}.gz`, 1 MB); `scripts/gen_ula_traces.sh` regenerates them with
  GHDL; ordinary test runs and CI need no GHDL.

Decisions and findings:

1. **GHDL on this Mac**: the `oss-cad-suite` `ghdl` binary refuses to start (macOS 27 dyld rejects its
   duplicate `LC_RPATH`). Worked around without touching the install: a private copy of `libexec/ghdl`
   with the extra rpaths removed and re-signed, run with `--GHDL1=` and `GHDL_PREFIX=`; the other files
   are symlinked. `gen_ula_traces.sh` takes `GHDL`, `GHDL1` and `GHDL_PREFIX`. (Not needed unless the
   goldens are regenerated.)
2. The ULA VHDL has no power-on initial values (an FPGA starts at 0, a simulator at 'U'). The
   script patches a *copy* to add them. The VHDL needs `--ieee=synopsys` and `-frelaxed`.
3. **Display end IRQ is at tick 98 of line 255 (graphics) / 249 (text)**, not the VHDL's hsync start
   (96): the real captures show it ~15 sixteenths of a microsecond (1.9 ticks) later than RTC-relative
   VHDL timing predicts, both ULA revisions agreeing. The VHDL models internal events, the capture
   measures the IRQ pin. We follow the hardware. (The VHDL-based co-sim covers CPU clock timing, not
   IRQ timing, so the two oracles do not conflict.)
4. **Interlace is modelled as the real machine does it**: field 0 = 312 lines, field 1 = 313; RTC at
   line 99 tick 0 (field 0) or tick 64 (field 1) so it is exactly 40,000 ticks apart (50.000 Hz); display
   end alternates 39,936 / 40,064 ticks apart.
5. **`IoSpeed` (open question 8.1) resolved for now in favour of the VHDL**: I/O (`FC00-FEFF`) and
   keyboard accesses are 1 MHz. The co-sim proves our model equals the VHDL, not that the VHDL equals a
   real Electron; the author documents it as "match original Electron". If a game or the OS later shows
   otherwise, `AccessKind::Io` is the one place to change. Not made configurable (no evidence yet).
6. **Granularity (8.2) resolved**: 2 MHz ticks are enough for CPU-visible timing (the co-sim compares at
   16 MHz resolution and agrees exactly). Video pixel output is still to be checked in M3.
7. The co-sim start-up offset (first access starts at tick 2) is a testbench artefact, documented in the test.
8. Not done in M1 (moved): the IRQ line itself against the VHDL (the captures cover it); the real OS run.

## M2: headless Electron (done)

**Result: the real OS 1.00 and BASIC II boot on our ULA, bus and `m6502`, first time, and run typed
commands and programs.** Commit: M2.

* `machine/memory.rs`: RAM, OS ROM, 16 paged ROM slots, `RomPage` (the `FE05` rule that slots 8 to 11
  ignore a write with bit 3 clear), `Region::of(addr, page)`, and each region's `AccessKind`. Slots 8 and 9
  are the keyboard; 10 and 11 are the one BASIC ROM; the FC/FD/FE pages are `Fred`/`Jim`/`Sheila`.
* `machine/keyboard.rs`: the 14x4 matrix read through the address bus (OR of the selected lines, high
  nibble 0), key names, `key_for_char`. Layout from Elkulator, cross-checked with ElectrEm's table.
* `machine/ula/mod.rs`: all of `FE00-FE0F` (enable/status, screen start, data shift, interrupt clear plus
  paging, counter, `FE07` mode/motor/caps/comms, palette), `Ula::tick`, `UlaRevision`.
* `machine/bus.rs`: `ElectronBus` implements `m6502::Bus`. Every read and write calls `access_cost`,
  advances the ULA by that many ticks, then does the access. `ticks` is the machine clock; `cpu.cycles`
  is not. IRQ is the ULA (or an external line); NMI is an edge flag.
* `machine/electron.rs`: `Electron { cpu, bus }`, `power_on`, `reset` (BREAK: RAM kept), `step`,
  `run_until`, `run_frame` (40,000 ticks).
* `machine/screen.rs`: `screen_text()` decodes the bitmap of text modes 3 and 6 with the OS ROM's own
  font (96 glyphs at `C000`, found by inspection), including the ULA's address wrap.
* Tests: `tests/boot.rs` (banner, exact prompt screen, `PRINT 6*7` = 42, a FOR loop program,
  `MODE 3`/`MODE 1` reach the ULA); `tests/cpu_bus.rs` (ROM code runs at exactly 2 MHz, RAM code at 1
  MHz, reset, RTC interrupt 50 times a second in 100 frames, display-end and RTC separately cleared,
  BREAK vs power-on, NMI edge) using hand-assembled "OS" images; unit tests everywhere.
  `examples/dump_screen.rs` prints the screen of a booted machine.

Decisions and findings:

1. **Reads of write-only ULA registers** (`FE01-3`, `5-F` bar `0` and `4`): `0xFE` by default
   (`UlaRevision::Issue6`, as MAME documents); `Issue4` returns the OS ROM byte. Both exist, default Issue 6.
2. **Unused FRED/JIM space and empty ROM slots read as the high byte of the address** ("open bus", as in
   Elkulator and atom-rs). A guess for real hardware, harmless for software that does not probe.
3. **Power-on RAM is all zeros.** atom-rs found that a reference emulator's start-up state is part of
   the contract of old ROMs. Elkulator's `resetmem` zeroes too. Revisit if a program needs random RAM.
4. **BREAK resets the ULA registers but not the beam or the power-on flag**; power-on resets everything.
5. **The start-up mode is 6** (set by the OS soon after, but also by the ULA's default).
6. **The banner has one glyph we show as `?`** (a character the OS draws itself after "Acorn Electron";
   bytes `18 3C 3C 7E 7E 00 7E 3C`). It is what the OS produced, not a defect. The prompt cursor is the
   OS's underline (`_`).
7. Typing: a key is held 4 frames and released for 4 (the OS scans on the 50 Hz interrupts); BASIC prints
   numbers right-aligned in 10 columns, so tests compare trimmed lines.
8. The M1 gate item "run the real OS to its first VBL-wait" is superseded by the whole boot working.
9. Coverage floors were reset to per-module values (the M1 placeholder floor of 98% for all of `src/`
   was only right for a three-file crate). They go up from here.

## M3: video (done)

**Result: the picture matches the real ULA design pixel for pixel, scanline by scanline, in all seven
modes, over awkward screen start addresses, with random palettes.** Commit: M3 + M4 (see below).

* `machine/ula/display.rs`: `Display` (the address counters of the VHDL: a 12-bit cell counter in units of
  8 bytes, a 9-bit row start in units of 64; loaded from `FE02/03` at the start of each field; stepping
  through the 640-pixel line, rewinding at hsync except on a row's last line; wrapping any address below
  `0800` to the mode's start), `Framebuffer` (640x256, one byte per pixel, colour bits R=1 G=2 B=4,
  `to_rgba`), the palette lookup `colour_of` (the VHDL's 16-entry table, as data), `pixel_value` (1, 2 and 4
  bits per pixel; interleaved bits).
* `Ula::tick(ram)` now draws: one tick = 8 pixels in the 80-byte modes; in the 40-byte modes a byte lasts
  two ticks and each pixel is two clocks wide. Blank lines (below the picture, and the two spare lines of a
  text row) are drawn black.
* **`tests/vhdl_video.rs`**: the second GHDL co-simulation. `scripts/vhdl/tb_video.vhd` hashes the RGB
  output of the real design for every 1024-cycle scanline; the script (16 set-ups: each mode, mode 7, start
  addresses `0000`, `0400`, `7E00`, `7400`, `7000`, `3140`, `7F80`, `6A40`) writes the mode, a random
  palette and the start address, then idles 2.5 fields. We hash our own pixels the same way, compare every
  line of every quiet field (about 10,000 lines), and they are identical. The VHDL's pixel output lags
  its beam by exactly 2 sixteenths-of-a-microsecond clocks (found by trying 0 to 16).
  `tests/golden/ula_video.{script,log}.gz` are committed (50 KB).
  Mutation checks: the wrap threshold, the text-mode row length, the 40-column pixel width, one palette
  entry, the row advance and the wrap base each make it fail.
* Finding: the first version of the script let a random palette show every colour the same, so one
  set-up checked nothing (a mutant survived). The generator now insists on contrast (it carries a copy of the
  palette map) and the test asserts every set-up's picture has at least 2 colours.
* Not done in M3 (deliberately): sub-tick effects (a register changing mid-tick), the border (outside
  the 640x256 picture the display is black), interlace (fields are drawn over each other).

## M4: front end (done)

* `ui/app.rs`: an eframe window: the 640x256 picture shown twice as tall (PAL lines are 2x a pixel) at an
  integer scale, menu bar (File: screenshot, quit; Run: BREAK, power off/on, pause, speed 25% to 1000%), a
  status line (mode, speed). F12 = BREAK, F10 = screenshot (PNG, `electron-YYYYMMDD-HHMMSS.png`). The
  emulation is paced by `ui/logic.rs::TickDebt` (ported from atom-rs's `CycleDebt`, now in 2 MHz ticks):
  it owes ticks for elapsed real time, runs them in slices of at most 40,000, and drops a backlog
  rather than spiral.
* `ui/keymap.rs`: host key to Electron key by position (US layout): host `;` is the Electron's `;`, host `'`
  is `:`, Tab = FUNC, End = COPY, Backspace/Delete = DELETE, F12 = BREAK; Shift/Ctrl/Alt = SHIFT/CTRL/FUNC.
  Not yet rebindable (atom-rs has a key-map window; later).
* `main.rs`: `electron-rs [ROM_DIR]`, `--help`; the ROM folder defaults to `roms/` then the folder beside
  the program.
* Tests: pure logic (`TickDebt`, scaling, key application), the window drawn headlessly through egui in
  three states (running, paused, no ROMs), emulation following the wall clock, screenshot written and
  decoded. The real window was launched: it starts and keeps running (checked for 6 s); I cannot watch it.
* **Speed** (`examples/bench.rs`, release, while a GHDL simulation was also running): about 38x real
  time in mode 6 and 19x in mode 0 (mode 0 draws and stalls the CPU more). The plan's budget was 20x.
  Fast enough; the per-tick work is cheap and there is headroom (nothing has been optimised yet).
* `examples/screenshot.rs` writes the picture of a booted (and optionally typing) Electron as a PPM;
  looking at it confirmed the boot screen is right ("Acorn Electron" and its logo glyph, BASIC, `>`). The `?`
  of M2's notes is the Electron logo character.

## M5: sound and tape (done)

**Result: the OS plays a note of 269 Hz through the ULA's counter, and `SAVE` then `LOAD` round-trips a
BASIC program through the ULA's cassette transmitter and receiver, a UEF file, and back.** Commit: M5.

* `machine/ula/serial.rs`: the ULA's one 16-bit counter doing three jobs, ported cycle by cycle (8 clocks
  per tick) from ElectronULA.vhd: **sound** (counts down from `FE06 x 256`, the speaker flips at zero),
  **cassette in** (times the high part of each pulse: over 5000 clocks is a 0 bit, under that a 1;
  detects leader tone, start bit, data bits; raises high-tone and receive-full), **cassette out** (free-runs
  so bits 12 and 13 are the 2400 and 1200 Hz waves; the transmitter state machine steps once per 1200 baud
  bit, raises transmit-empty, shifts `FE04`). It also reports what it transmits (`TxEvent::Tone`, `Byte`)
  for the recorder.
* `machine/tape.rs`: `TapeImage` (chunks: carrier, byte, gap), UEF reader (plain or gzip; chunks 0100,
  0110, 0111, 0112, 0116; others ignored) and writer, `catalogue()` (BBC/Electron block format),
  `Tape` (the deck: turns chunks into pulses in 16 MHz clocks, plays only while the motor runs, records).
* `machine/sound.rs`: the box-average sampler from atom-rs, now fed a fraction of each 2 MHz tick.
* `ElectronBus` ticks the tape, the speaker sampler and the recorder with the ULA.
* UI: `ui/audio.rs` (cpal output with DC blocker and fades, from atom-rs), Tape menu (insert UEF, eject,
  rewind, save recording as UEF; `rfd` dialogs), Sound menu (mute, volume), fast tape (run at 100x while a
  tape is playing), `--tape FILE`, `src/cli.rs`. Tests never open the sound card.
* Tests: 12 serial tests (note frequency 268-270 Hz for `FE06` = 116; counter 0 and 1 are a still-ish
  speaker; receiving a leader and five bytes; noise ignored; transmitter sends `A5` and reports it; 2400 Hz
  idle tone: 4780-4820 edges a second), 16 tape tests, sampler tests, and two integration tests:
  `tests/sound.rs` (`SOUND 1,-15,53,100` through the real OS: 266-272 Hz; a still speaker is a flat line)
  and `tests/tape.rs` (**`SAVE "HI"`, recorded, catalogued, written to UEF and read back, `NEW`, `LOAD
  "HI"`, `LIST`, `RUN` prints HELLO FROM TAPE**).

Decisions and findings:

1. **Sound pitch follows the VHDL**: the speaker flips every 256 x S + 1 clocks of 16 MHz, so a note of
   16 MHz / (2 x (256 S + 1)). For the S = 116 that the OS writes for pitch 53 (found by running `SOUND` and
   watching `FE06`; `examples/probe_sound.rs`), that is 269.4 Hz. The AUG's formula (1 MHz / (16 (S+1)) for
   the flip rate) gives 267 Hz, Elkulator 264.8 Hz, middle C is 261.6: all within 3%. I could not listen.
2. **Bug found by the round trip:** the transmitter's idle time includes each byte's own stop bit (two cycles
   of 2400 Hz). Recording that as leader tone inserted a stray cycle between bytes; on playback the
   receiver saw a tone and raised high-tone after every byte, and the OS never reached its header state
   (`$C2` flipped between 1 and 3 for ever). The recorder now subtracts the stop bit, so bytes are
   back to back, as on a real tape. (Chased with a throwaway probe that logged `$C2` and the ULA's
   interrupt flags per instruction; probes deleted.)
3. Receiving needs no "press PLAY": the motor bit alone decides if the tape moves; a tape in the deck
   starts at its beginning when inserted.
4. A tape's idle high-tone interrupts between bytes are real (the receiver goes back to tone after a
   stop bit unless a start bit follows at once); the VHDL does the same.
5. **Not done:** CSW tapes, tape through the speaker, the tape catalogue window, a fast-load trap (fast
   tape just runs the machine at full speed while the motor runs). Sound could not be listened to; only
   measured.
6. A scratch file `/tmp/display.rs.orig` and friends are mine only; nothing outside the repo is needed.

## M6: debugger (done)

**Result: atom-rs's debugger now drives the Electron: breakpoints (with conditions), watchpoints, logging
watches, step / step over / step out / run to, instruction history, the command box, and a window for the ULA.
Nine integration tests run it against the real OS.** Commit: M6.

* Ported from atom-rs (copied, then adapted; names: `Atom` to `Electron`, cycles to ticks, `crate::cpu` to
  `m6502`): `machine/debug.rs` (Debugger: breakpoints, watchpoints, traces, history, step-out counter),
  `condition.rs` (`a==5 && [0200]>2`), `debug_session.rs` (`Command`, `DebugSession`: running or stopped and
  why), `debug_console.rs` (Atomulator's commands plus `set`, `over`, `out`, `trace`, `history`).
* `ElectronBus` has `debug: Debugger`; `read`/`write` note watched accesses (after the ULA has held the
  clock, with the time in ticks), `poke` writes RAM without time. `Electron::step` records history and
  feeds step-out; `run_ticks` is the debugger-aware run; `step_over_target` finds `JSR`'s return address.
* UI: `ui/debug/` windows (CPU with editable registers and flags, disassembly following the PC, memory with
  ROM/RAM/I-O colouring and a poke box, breakpoints, instruction history, command box) and a new
  **ULA registers** window (`hardware_window.rs`: mode and screen start, the beam, interrupt status and
  enables, ROM page, counter, comms mode, motor, palette, cassette). `Debug` menu opens them; `--debug`
  opens them all. Pause/Resume is now the debug session's, and a breakpoint stops the emulation and says why
  in the status bar.
* Tests: the ported unit tests (about 120), plus `tests/debugger.rs` against the real OS: stop at `OSWRCH`
  (`FFEE`), change A while stopped and the OS prints the changed letter; step over a call into the OS;
  write watches on the screen memory (the OS erases the cursor then draws `Z`: its font rows `7E 06 ... 7E`
  were seen); single-stepping and the JSR return address on the stack; the NMI and IRQ buttons reach the
  real handlers; conditional breakpoint `if a==21` skips the first call; step out of an OS routine, and not
  fooled by an NMI handler's RTI in the middle; history shows how it got to the breakpoint.

Decisions and findings:

1. The Electron has no video-RAM region of its own (the screen is RAM), so the memory window's "video RAM"
   colour is gone, and `poke` accepts `0000-7FFF` only.
2. The debugger's "frame" step is 40,000 ticks (20 ms), no longer the 6847's 262 lines of 64 cycles; the test
   that pinned the 6847's frame length now checks two fields of 312 and 313 lines are 40,000 x 2 ticks.
3. `OSWRCH` is at `FFEE` on the Electron (it was `FFF4` on the Atom).
4. A UI timing test depended on the wall clock and failed once under load; it now checks only "ran, and
   not more than the catch-up limit".
5. Still not done in the debugger: clicking buttons in the windows is not tested (no UI harness; the same as
   atom-rs), and breakpoints are not saved between sessions.

## M7: Plus 1 and Plus 3 (done, with one known limitation)

**Result: the real Plus 1 ROM, the Plus 3's ADFS ROM and a WD1770 model work: `ADVAL` reads joysticks
through an emulated converter, the printer port captures output, the Plus 3 boots as "Acorn ADFS", lists
Acorn's Welcome disc, and `SAVE`/`LOAD`/`RUN` round-trip a program on an ADFS disc image, every byte of a
transfer an NMI.** Commit: M7.

* **ROMs** (committed, README notice extended, `scripts/fetch_roms.sh` re-checks them): `plus1.rom` (4K,
  "Electron Expansion 1.00", including an RS423 menu entry), `adfs.rom` ("Acorn ADFS 1.00"), `dfs.rom` ("ACP
  1770 DFS 2.20"), all from the `roms` folder of the Elkulator v1.0 Windows release
  (`elkulator.acornelectron.co.uk`). Found by checking GitHub (no ROMs in any emulator repo: ElectrEm's README
  says the copyright status is uncertain) and then the emulators' own download pages. Its OS and BASIC are byte for
  byte our `os100.rom` and `basic2.rom` (same SHA-256), which independently confirms both sources.
  `testdata/discs/WelcomeDisc.adf` (Acorn's Welcome disc, 320K ADFS) is fetched by `scripts/fetch_testdata.sh`
  from the same zip (not committed).
* `machine/expansion.rs`: `Plus1` (ADC at `FC70` with Elkulator's reading of the converter, status at `FC72`
  with fire buttons low and a busy bit for 80 ticks, printer data at `FC71` collected in `printer`; two
  analogue `Stick`s) and `Plus3` (the WD1770 at `FCC4-FCC7` and a control register at `FCC0`; the chip model
  is atom-rs's `fdc1770.rs` unchanged except that its register constants are public and it reports its data
  request; the Plus 3 translates its own control bits to the chip's: bit 1 selects drive 1, bit 2 the side,
  bit 3 single density).
* `machine/disk.rs` (from atom-rs, generalised): `sectors_per_track` and `sequential` (ADFS images are 16
  sectors a track and two-sided ones hold side 0 then side 1), `from_adfs_bytes`, `from_file` (by
  extension: `.ssd .dsd .adf .adl .adm .ads`).
* `Electron::fit_plus1/fit_plus3/remove_*`, `insert_disk`, `eject_disk`, `DiscRoms`. The bus gives `FC00-FCFF`
  to the expansions, ticks the Plus 1 each tick and the 1770 each 1 MHz cycle, and turns the controller's data
  request into NMI edges. `Memory::load_rom_repeated` (a 4K ROM fills its 16K slot by repeating).
* UI: Hardware menu (Plus 1, Plus 3, joystick on arrow keys + Space, save printer output), Disc menu (insert,
  eject, save image per drive), `--plus3`, `--no-plus1`, `--disk FILE`, `--disk1 FILE`. Plus 1 is on by default,
  Plus 3 off (a Plus 3 makes ADFS the default filing system, so tapes then need `*TAPE`).
* Tests: 14 expansion unit tests (converter channels and clamping, status bits, printer, control translation,
  a sector read with 256 NMI edges, geometry, extensions) and `tests/expansion.rs` with the real ROMs: `*HELP`
  lists the Plus 1 ROM and not without it; `ADVAL(1)`, `(2)`, `(3)` follow the sticks (32768 centred, 256 and
  65280 at the extremes; `ADVAL(0)` shows both fire buttons); `*FX5,1: VDU 2` sends `PRINT` output to the
  printer port and `VDU 3` stops it; the Plus 3 boots into ADFS, `*CAT` lists the Welcome disc, a program is
  saved to the disc, `NEW`, loaded, listed and run, the catalogue then lists it; `*INFO`. All pass.

Findings and decisions (several were found by disassembling the ROMs with `examples/dis.rs`):

1. **The ADFS ROM probes the hardware and silently disables itself on failure.** It reads back `FCC5` and
   then reads **`FCC0`, requiring bits 0-1 not both clear**; an open bus reads `FC` (so it failed), Elkulator
   returns `FE`. Reads of `FCC0-FCC3` now give `FE`. (The `*HELP` list and boot banner simply lacked ADFS until
   this was found: its workspace byte `DFF` held `40`.)
2. **The DFS ROM pages itself in with a fixed `FE05 = 83`**, so it must be in ROM slot 3 (it spun forever
   executing open bus in slot 14). ADFS may be anywhere; slot 15 is highest priority, so ADFS is the default.
3. **NMI source: data request only.** ElectrEm's notes say the Plus 3 has the 1770's interrupt line
   unconnected. With the interrupt request also on NMI, ADFS worked but the DFS ROM was thrown off; data
   request only works for ADFS too.
4. The Plus 1 ADC follows Elkulator's `adc.c`: the result is the difference of two axes centred on 128, the
   axis inverted (`-pos`); the busy bit clears after 80 ticks. Plus 1 registers are exact addresses
   (`FC70-FC72`); the real chip's decoding may mirror them. The RS423 ports (`FC60-FC6F`) are not emulated
   (the ROM lists them).
5. **The DFS ROM needs workspace RAM in its own slot (fixed after M9).** It looked as if it saw the disc but
   never read it: after a probing seek it issued no read command. The cause was not the controller. The DFS
   image is 11K (`$8000-$ABFF`); from `$AC00` the file is all zero and the ROM reads and writes `$B500-$BFFF`
   as its private workspace (found by tracing the PC and the OSWORD parameter block at `$B790`, which read
   back as zero). With that area read-only the sector count was always 0, so nothing was ever read. Now
   `Memory::set_workspace_ram(slot, offset)` makes the tail of a slot writable; `fit_plus3` does it for the
   DFS from `$AC00`, and save states carry the contents. `*CAT`, `*LOAD` and `*SAVE` work on a DFS disc
   (`tests/expansion.rs`). `DiskImage::add_file` now puts files in directory `$`, which DFS needs to find them
   (they were in directory ` `).

   **Checked against Elkulator** (the `dmcoles/elkulator` fork, `src/mem.c`): it also loads `dfs.rom` into bank 3
   and makes that whole 16K bank writable (`if (extrom && rombank==0x3 && plus3 && dfsena) dfs[addr&0x3FFF]=val;`),
   so Elkulator agrees that this ROM needs RAM in its own slot; ours is narrower (only `$AC00` up, where the
   image is zero). Its ADFS is in bank 15, as here. The Solid Elite README (ebenupton/solid-elite-acorn-electron)
   runs on "a Plus 3 with the ACP 1770 DFS and sideways RAM" and says DFS in a slot below 12 has only been tried
   in emulators. I found no source saying what a real Plus 3 does, so whether the hardware gives the DFS
   ROM RAM there remains unknown.
   **UI:** the Hardware menu has "Start the Plus 3 in DFS, not ADFS" (`--dfs` on the command line, remembered in
   the settings). It puts ADFS in slot 2, below the DFS in slot 3, so DFS has priority (`DiscRoms::dfs_first`).
   `*DISC` then switches to DFS from ADFS and `*ADFS` goes the other way, but ADFS refuses a DFS disc ("Bad FS
   map"), as it should.
6. Not done: the cartridge slots as a feature (any ROM can be loaded into a slot through
   `Memory::load_rom`, but there is no menu item yet), banked cartridges (Mega Games Cartridge), RS423, JIM
   paged RAM, ADFS formatting (needs `*FORM` and the write-track command: atom-rs's chip clears the track only),
   saving disc changes automatically (use Disc > Save disc image).

## M8: polish (done)

* **Save states** (`machine/snapshot.rs`): gzipped JSON of the CPU, RAM, ULA (registers, beam, the cassette
  engine), keyboard, Plus 1, and the Plus 3's discs and control register. Not saved: ROMs, breakpoints, the
  picture (redrawn from the next field), the tape deck, the 1770's internal state (it starts idle). Loading fits
  or removes the Plus 1 and Plus 3 to match, checks the needed ROMs exist *before* changing anything, and
  refuses a bad file, a newer version, or missing ROMs leaving the machine untouched. File menu (Save/Load
  state...) and F6 / F7 quick save and load. `tests/snapshot.rs`: a restored machine runs identically to the
  original (same RAM, registers, clock, ULA state and screen after typing and running more), the picture is
  redrawn the same, a snapshot with a Plus 1, a Plus 3 and a disc with a saved file loads into a bare Electron
  and the file is there (`LOAD`, `RUN`), and the other way round; size under 120 KB.
* **Settings** (`ui/settings.rs`, from atom-rs): `~/.config/electron-rs/settings.json` (Plus 1, Plus 3,
  volume, mute, fast tape, keyboard joystick, speed); missing settings take their defaults; the command line
  wins; the file is written only when something changes (and never in tests: `ElectronApp::new` does not persist,
  `with_settings(.., persist = true)` does). The GUI was run and wrote no file until something changed.
* **Help and About** (`ui/help_window.rs`, F1); the special keys and every menu are tested to be mentioned.
* A race fixed: a screenshot test changed the process's working directory, breaking other tests that ran
  at the same time (found when a snapshot test could not see `roms/`). Screenshots now take a folder.
* Not done: a key-mapping window (the map is fixed in `ui/keymap.rs`), `--run TEXT` auto-typing, a cartridge
  menu.

## M9: releases (done as far as it can be here)

* `.github/workflows/release.yml` (from atom-rs): pushing a tag `v*` builds Linux x86_64 and arm64 (on Ubuntu
  22.04, glibc 2.35), macOS arm64 and x86_64, Windows x86_64 and arm64; tests the ones that can run what they
  built; smoke-tests the program (`--help` prints `USAGE:` and `electron-rs [OPTIONS]`; a bad option exits 2);
  packages each with `roms/`, the README and the licence; adds `SHA256SUMS.txt` and creates the release.
  `.github/release-notes.md` is the download table. **Not run: there is no GitHub remote and I did not push or
  tag anything.** `tests/binary.rs` runs the same smoke test locally against the built binary.
* README rewritten: what it is, what is checked against what, build and run, the test table, limitations, the
  licence and ROM notice. Screenshots in `docs/` (`boot.png`, `colours.png` mode 2, `graphics.png` mode 1) made
  by `examples/screenshot.rs`, and looked at.
* Badges (`badges/tests.svg`, `coverage.svg`) are set to today's numbers; CI updates them on `main`.

## Where this leaves things

All nine milestones are done and committed, with the exceptions listed above. What has *not* been done and
needs a human:

1. ~~Create the GitHub repository and push~~ Done: <https://github.com/harrowm/electron-rs>; CI passes and v0.1.0 is released.
2. **Listen to it and watch the window.** Sound and the egui window were measured and smoke-tested only.
3. ~~The DFS ROM does not read discs~~ Fixed: see M7 finding 5.
4. **Play real software.** There is no game archive for the Electron in the tests (the first piece of real
   software beyond the OS and BASIC is Acorn's Welcome disc, read but not run). Raster-effect games are the test of
   the video timing at sub-tick level.
5. Decisions I made on your behalf, to review: the licence header (GPL-3.0-or-later) and the ROM sources
   (section 9 of this plan and the README); the default of Plus 1 on and Plus 3 off; ADC semantics copied from
   Elkulator; sound pitch following the VHDL.
