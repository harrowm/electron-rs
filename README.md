# electron-rs: an Acorn Electron emulator in Rust

![Tests](badges/tests.svg)
![Coverage](badges/coverage.svg)
![Rust 2024](https://img.shields.io/badge/rust-2024%20edition-orange.svg)

<p align="center">
  <img src="docs/graphics.png" alt="MODE 1 graphics drawn by BASIC" width="480">
  <img src="docs/colours.png" alt="MODE 2 colours" width="480"><br>
  <em>BASIC drawing in MODE 1 (left) and printing in MODE 2's 16 colours (right), on the emulated Electron.</em>
</p>

A cycle-accurate emulator of the Acorn Electron (1983), written in Rust. The
CPU is the [`m6502`](https://crates.io/crates/m6502) crate; the ULA (video,
sound, tape, memory contention, interrupts), memory, keyboard, Plus 1 and
Plus 3 are modelled here. It is the sister project of
[atom-rs](https://github.com/harrowm/atom-rs) and follows the same patterns:
all Rust, every chip a small documented module, and tests that compare against
independent oracles rather than the author's own idea of the hardware.

* **The ULA is checked against the real design.** hoglet67's
  [ElectronULA.vhd](https://github.com/hoglet67/ElectronFpga) (a
  reverse-engineered model of the real chip) is simulated with GHDL, and our
  model must agree with it: when the CPU's clock is held for every one of
  114,007 scripted bus accesses in all seven modes, and what is drawn on every
  scanline over about 10,000 lines (all modes, awkward screen start addresses,
  random palettes). Interrupt and frame timing are also compared with
  logic-analyser captures of two real Electrons (Ferranti and Synertek ULAs).
* **The Electron's contention is modelled.** The ULA stops the CPU's clock
  to share RAM: ROM at 2 MHz, RAM and I/O at 1 MHz, and in modes 0 to 3 RAM is
  held until the line's picture is over.
* **Machine:** 32K RAM, OS 1.00, BBC BASIC II, all modes 0 to 6 drawn tick by
  tick (so mid-frame changes work), the keyboard read through the address
  bus, palette, sound, 1200 baud cassette in and out (UEF files).
* **Expansions:** the Plus 1 (analogue joysticks, printer port, its ROM) and the
  Plus 3 (WD1770 disc controller with two drives, ADFS and DFS; `.adf` `.adl`
  `.ssd` `.dsd` images).
* **Front end:** an [egui/eframe](https://github.com/emilk/egui) window; sound
  through cpal; a debugger made of separate windows (CPU, disassembly, memory,
  breakpoints with conditions, watchpoints, instruction history, a command box,
  and the ULA's registers); save states; remembered settings; screenshots.

See [`plan.md`](plan.md) for the design, the sources it drew on, the
milestones and a log of every decision and finding.

## Build and run

You need Rust (stable). The ROMs are in `roms/`, so there is nothing to fetch.

```sh
cargo run --release                          # a plain Electron with the Plus 1
cargo run --release -- --tape game.uef       # with a tape in the recorder
cargo run --release -- --plus3 --disk game.adf    # the Plus 3, with a disc
cargo run --release -- --debug               # with all the debugger windows
cargo build --release                        # binary: target/release/electron-rs
```

Options: `--tape FILE`, `--plus3`, `--dfs` (start the Plus 3 in DFS instead of ADFS), `--no-plus1`, `--disk FILE`, `--disk1 FILE`,
`--debug`, and a ROM folder as the last argument. Press **F1** in the window
for the keys and menus (F12 is BREAK, F6 / F7 quick save and load, F10 takes a
screenshot). Loading a tape: `*TAPE` if a Plus 3 is fitted, then `CHAIN ""`
(or `*RUN`), and the machine runs flat out while the tape plays.

## Testing

```sh
cargo test                       # unit and integration tests (about 350)
./scripts/fetch_testdata.sh      # real-hardware captures, Acorn's Welcome disc
REQUIRE_TEST_DATA=1 cargo test   # fail, rather than skip, if test data is missing
cargo llvm-cov                   # coverage; floors per module in coverage-floors.txt
```

| What | Against what |
|---|---|
| CPU | the `m6502` crate's own suites (SingleStepTests, Klaus Dormann, Bruce Clark) |
| Clock stretching, every access in every mode | the ULA VHDL under GHDL (`tests/vhdl_cosim.rs`) |
| Every scanline of every mode | the ULA VHDL under GHDL (`tests/vhdl_video.rs`) |
| Frame and interrupt timing | logic-analyser captures of real machines (`tests/hardware_timing.rs`) |
| The whole machine | the real OS, BASIC, Plus 1 and ADFS ROMs: boot, typing, `SAVE`/`LOAD` through the tape and disc hardware, sound pitch, joystick, printer, the debugger |
| Parsers | damaged and random input of every kind (UEF, discs, save states, settings) |

`./scripts/gen_ula_traces.sh` regenerates the VHDL reference traces (it needs
GHDL; ordinary test runs and CI do not).

## SD card (MMFS)

The Plus 1's printer port can carry an SD card, as on real hardware, and the real
[MMFS](https://github.com/hoglet67/MMFS) ROM drives it: `*DCAT` lists the discs on the card, `*DIN 0 n`
mounts one, and `LOAD`, `CHAIN`, `*RUN` and `*SAVE` work on it, with `PAGE` at `&E00` as on a tape
machine. The card is an MMB file (many 200K disc images in one file, no FAT32); saves are written to
the file in place, and the first write keeps a copy of the original as `NAME.mmb.bak`. Tape games' loaders
ask for "the next file"; a small layer in the emulator answers those requests from the title's disc (see
`plan_menu.md`, 7.2 to 7.4), so nearly all of the Acornsoft and A&F games in the TOSEC collection run from the card,
Elite from its own disc image (fetched once from elite.bbcelite.com).

```
./scripts/fetch_mmfs.sh                         # the MMFS ROM is downloaded, not included
electron-rs --card games.mmb --run '*MENU\n'    # fit a card and type *MENU for you
electron-rs --archive                           # download the Acornsoft tapes once, build a card, run its menu
```

## The menu builder

`electron-menu` (a second program in this crate) builds a menu and a series of
disc images from a collection of Electron tapes, and records everything it
learns in a JSON catalogue. It reads the Internet Archive's TOSEC collection of
Electron tapes (downloaded once into `~/.cache/electron-menu`), keeps the
titles by one publisher, plays each tape in the emulator, makes a DFS disc from
its files and starts that too, and puts the titles that ran on the discs.

```
cargo run --release --bin electron-menu -- all --company Acornsoft
cargo run --release -- --card menu-out/acornsoft.mmb --run '*MENU\n'
```

Other commands: `verify` (play every tape and start every converted title from the card; `scripts/overnight_verify.sh`
re-runs them all, about two hours), `why TITLE` (what one title asked for and where it ended), `list`, and
`build --format ssd --only TEXT` (a small set of floppy discs of the titles whose names contain TEXT; the whole
collection only fits on a card). A tape whose loader reads its blocks with the cassette OS itself (Elite's) is kept on the
card as its own tape and played into the emulated cassette deck (`tape_backed` in the catalogue; see `plan_elite.md`).

See `plan_menu.md` for how it works, what it found, and what it cannot do.

## Limitations

* The DFS ROM keeps its workspace in its own ROM slot, so that slot is part
  RAM here (as in Elkulator); whether real hardware does that is not known.
  See the M7 notes in `plan.md`.
* No CSW tapes, no cartridge-slot menu, no RS423, no Master RAM Board or turbo
  board, no teletext (the Electron has none).
* The video is drawn progressively (the real signal alternates 312 and 313
  lines; the interrupt timing models that exactly).
* I could not listen to the sound or watch the window; both were measured and
  smoke-tested, not experienced.

## Licence

electron-rs is licensed under the **GPL, version 3 or (at your option) any
later version** (see [`LICENSE`](LICENSE)). The reverse-engineered ULA model in
[hoglet67/ElectronFpga](https://github.com/hoglet67/ElectronFpga) (GPL-3.0) is
the main reference for the ULA's behaviour.

### The ROMs

The files in `roms/` are **not** covered by this project's licence and are not
my work. They are Acorn Electron system ROMs, which are copyright Acorn
Computers (and the other authors of the ROMs below):

* `os100.rom` (the operating system, OS 1.00) and `basic2.rom` (BBC BASIC II),
  copied unchanged from the
  [hoglet67/ElectronFpga](https://github.com/hoglet67/ElectronFpga) repository
  (`roms/os100.rom` and `roms/Basic2.rom`);
* `plus1.rom` (the Plus 1 expansion ROM), `adfs.rom` (the Plus 3's Advanced
  Disc Filing System) and `dfs.rom` (a Disc Filing System ROM), copied
  unchanged from the `roms` folder of the
  [Elkulator](https://elkulator.acornelectron.co.uk) v1.0 Windows release,
  which has distributed them for years. (Its OS and BASIC are byte for byte the
  same as the two above.)

They are here so that the emulator can run: without them an Electron emulator
cannot start. If you hold the rights to any of them and would like one removed,
please open an issue and it will be.

| File | SHA-256 |
|---|---|
| `os100.rom` | `b63f851d79498f598999d923b7c9f62e2525c34f0b9cd2d4b328b89d622dcda4` |
| `basic2.rom` | `45bd55dc0f6f0f8f1fe9e2481de7def206565eec8f600ba3068b849ca4132079` |
| `plus1.rom` | `c27757c22a439d6af0a6f075ec5be7ff8b64b3e4cbd0decc08a42cfdd02b4ceb` |
| `adfs.rom` | `50802209384efb6e172fe6cecd28b9ea02433e0edb54994d2e42d709bc9a4411` |
| `dfs.rom` | `714e675e8df826a5a76026d7f6e4d7c492c6fc47872410566856f3c6d3719a27` |
