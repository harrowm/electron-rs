# electron-rs: notes for Claude

Cycle-accurate Acorn Electron emulator in Rust (eframe/egui, cpal), built the way `~/atom-rs` was (same patterns:
bus-driven clock, one small documented module per chip, headless-testable logic, coverage floors, CI). Licence GPL-3.0-or-later.
GitHub: harrowm/electron-rs (`origin`, branch `main`). The CPU is the `m6502` crate (also `~/m6502`); do not put CPU code here.

## Commands

```sh
cargo test --release                      # about 480 tests; ones that need downloaded data print SKIPPED (REQUIRE_TEST_DATA=1 makes them fail; CI sets it)
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings # what CI runs (see "scratch examples" below)
./scripts/check_coverage.sh               # per-module floors in coverage-floors.txt; floors only go up (`--raise`)
./scripts/fetch_roms.sh; ./scripts/fetch_mmfs.sh   # roms/ needs os100, basic2, dfs, adfs, plus1 and eswmmfs.rom
```

Programs: `electron-rs` (the emulator: `--dfs --disk X.ssd`, `--card X.mmb --run '*MENU\n'`, `--tape`, `--archive`, `--debug`) and
`electron-menu` (scan, verify, why, trace, build, list, all; options in its `--help`).

## Layout

`src/machine/` the Electron (ULA, memory, keyboard, tape, disks, Plus 1/3, SD card, MMB, **`tapeshim.rs`** the tape-on-disc shim),
`src/ui/` egui front end, `src/menu/` the menu builder (`catalogue`, `convert`, `build`, `verify`, `cli`, `archive`...),
`catalogue/electron.json` (everything the builder has learned about each title: **committed**, results are data), `tests/`, `plan*.md`.
Dependency direction: `ui` -> `machine`; `menu` uses `machine` (it runs the emulator headless through `verify::Rig`).

## Plans (read these before changing the menu or the shim)

* `plan.md` the emulator's own log; `plan_mmc.md` the SD card; **`plan_menu.md`** the menu builder, the shim, every title-specific fix;
  **`plan_elite.md`** Elite, the loader trace, tape-backed titles and the decisions. Log decisions there as you make them.

## Things that are easy to get wrong

* **Results go stale.** `verify` only runs titles with no result, so a title that passed once keeps it however much the emulator
  changes. After a change to `src/machine/`, clear the card results (`scripts/overnight_verify.sh` does it for all, about 2 hours,
  writes `/tmp/menu-run/overnight_report.txt`; nothing is committed) or clear a few and run `electron-menu verify`. Spot-check
  with ~80 random titles plus the ones that depend on what you touched (Hobgoblin, Astroplumber, Ket Trilogy, Last Ninja,
  Ransack, Warehouse...).
* **"waiting" means "no error and a static picture", not "works".** Compare `disc_similarity` (the card picture against the
  tape's). "blank" can be the verifier catching a black frame (Pengwyn). A tape that "stops" can be a harmless message in its loader.
* The shim only exists on the **card** machine (`Bus::select_title`); floppy discs have none. The floppy menu is a BASIC
  program with a DATA line per title and does not fit in memory for more than a few dozen titles (use `build --format ssd --only X`).
* The tape OS keeps a header buffer at `&3BE` to `&3CE` (load, exec, block number, length, flags, spare bytes) that protected
  loaders read; the shim fills it in (`electron.rs`, `last_block`, `#block` and `#spare` in `SEQ`).
* Hand-written catalogue fields, never overwritten by a refresh: `notes`, `include`, `tape_backed`. Elite's Moxon disc image
  is the one on the menu; the tape-backed Elite title is `include: false` and verified every time.
* egui reports a shifted key by what it types (Shift+1 is `!`, not `1`) when it has a name for it, else by position: the
  keyboard code tracks `physical_key` for this (`ElectronApp::held_keys`). Keep it that way.
* Keep `egui` key handling, the keymap and the typist (`machine/keyboard.rs`) in step.

## Working agreements with the owner

* Commit/push only when asked (or told to proceed). Never force-push. Never send the owner's email to external services.
* End commits with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; use `git commit -F file` if the message has backticks.
* They/them for people whose pronouns are unstated.
* When the owner is away, make sensible decisions and write them down (the plans, commit messages).
* Scratch tools live in `examples/zz_*.rs`, which are excluded locally in `.git/info/exclude` (so `cargo clippy --all-targets` fails
  on them; lint what is tracked: `cargo clippy --lib --bins --tests --example bench ... -- -D warnings`, or CI will do it).
* The disk can fill (the `target/` folder is 12 GB with debug and coverage builds). `cargo clean --release -p electron-rs` frees a
  little; a failed link then leaves a broken, non-executable test binary behind, which that also clears. Ask before deleting caches.
* Keep the README accurate and the test-count badge honest.
