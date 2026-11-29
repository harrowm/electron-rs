# electron-rs: an Acorn Electron emulator in Rust

![Tests](badges/tests.svg)
![Coverage](badges/coverage.svg)
![Rust 2024](https://img.shields.io/badge/rust-2024%20edition-orange.svg)

A cycle-accurate emulator of the Acorn Electron (1983), written in Rust. The
CPU is the [`m6502`](https://crates.io/crates/m6502) crate; the ULA (video,
sound, tape, memory contention, interrupts), memory, keyboard, Plus 1 and
Plus 3 are modelled here. It is the sister project of
[atom-rs](https://github.com/harrowm/atom-rs) and follows the same patterns.

**Status:** under construction. See [`plan.md`](plan.md) for the design, the
sources, the milestones and the decision log.

## Build and test

```sh
cargo test                       # unit and integration tests
./scripts/fetch_testdata.sh      # real-hardware captures used by the timing tests
REQUIRE_TEST_DATA=1 cargo test   # fail, rather than skip, if test data is missing
```

## Licence

electron-rs is licensed under the **GPL, version 3 or (at your option) any
later version** (see [`LICENSE`](LICENSE)). The reverse-engineered ULA model in
[hoglet67/ElectronFpga](https://github.com/hoglet67/ElectronFpga) (GPL-3.0) is
the main reference for the ULA's behaviour.

### The ROMs

The files in `roms/` are **not** covered by this project's licence and are not
my work. They are the Acorn Electron's operating system (`os100.rom`, OS 1.00)
and BBC BASIC II (`basic2.rom`), which are copyright Acorn Computers. Both are
copied unchanged from the
[hoglet67/ElectronFpga](https://github.com/hoglet67/ElectronFpga) repository
(`roms/os100.rom` and `roms/Basic2.rom`), which has distributed them for years
so that the emulator and FPGA designs can run. They are here for the same
reason: without them an Electron emulator cannot start. If you hold the rights
to any of them and would like one removed, please open an issue and it will be.

| File | SHA-256 |
|---|---|
| `os100.rom` | `b63f851d79498f598999d923b7c9f62e2525c34f0b9cd2d4b328b89d622dcda4` |
| `basic2.rom` | `45bd55dc0f6f0f8f1fe9e2481de7def206565eec8f600ba3068b849ca4132079` |
