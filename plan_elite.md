# Plan: Elite from the SD card

Goal: Elite (Acornsoft, 1984) loads and runs from the card, like the other titles. Decisions are logged here in order.

## Starting point (2026-12-02)

* The tape (`Elite (1984)(Acornsoft).uef`) plays fine on a tape machine (verify: tape `running`).
* Files on the tape: `ELITE` (BASIC loader, &1900), `ELITEdata` (&0E00, exec &1C00, 4995 bytes), then 76 one-block files all named
  `ELITEcode` (load &0D73, 256 bytes each, last 19), then `V1`.
* The converted disc has too many files for a DFS disc (31 max) so the title is `include: false`; the catalogue also lists a disc image
  of Elite from elite.bbcelite.com (`discs`, id `acornsoft/elite`), never verified (`disc_result: None`).
* Past verify of the converted tape: `disc: waiting`, alike 29% (it is not the same as the tape).

## Log

### 2026-12-02: what already works, and what the goal is

* Moxon's disc image (`acornsoftelite.ssd`, in the catalogue as a `discs` entry with a `url`) **boots and plays from the card**: from
  `*DBOOT 1` and from the real menu on a built card (menu position 177 of 572). Title screen with the rotating Cobra, `N` (held) goes to
  the commander status screen. So the card already has a working Elite; the build does not verify it (disc images from a `url` are
  trusted and never run by `verify`).
* What does **not** work is the tape title: the converted tape runs on the card as `waiting`, 29% like the tape, and is `include: false`.
  Its loader reads 76 one-block files named `ELITEcode`, which a 31-file DFS disc cannot hold and a disc filing system cannot serve as
  "the next block".
* **Decision:** the goal is to make the tape title itself work from the card (built from the TOSEC tape, no download of someone else's
  disc), and to keep Moxon's disc as the fallback. Method: find out exactly how the tape loader reads its blocks, then either turn the
  blocks into one disc file plus a shim, or serve the blocks from the shim.
* Scratch tools (examples, to be deleted or kept as `zz_*`): `zz_elite` (dump a tape's files), `zz_dis_file` (disassemble a file at an
  address), `zz_elite_disc` (boot an SSD from a card, press keys, write pictures), `zz_elite_menu` (start a title from the menu),
  `zz_menu_find` (find a title's menu position).

### 2026-12-02: how the tape loader reads its blocks (traced)

* Traced with `zz_elite_trace` (plays the tape, logs jumps between user code and the OS ROM). The loader is Ian Bell's protected one:
  it decrypts itself through the `OSBPUT` vector (`&FFD4` x74 from `&1E39`), points `CNPV`/`IND2V` (`&0224`, `&0228`) at an `RTS` in zero
  page (`&0088`), hooks `IRQ1V` (`&0204` -> `&0C17`) and `OSWRCH` (`&020E` -> `&0B08`; every character the OS prints while it reads a
  tape file decrypts one more byte of memory), and runs `*/ELITEcode` once. Control returns through an `RTS` at `&0087` (the files' exec
  address) to a return address it left on the stack.
* **It never asks the filing system for the 76 blocks.** After the one `*RUN` the only OS entries are `OSWRCH`, `OSBYTE`, `OSWORD`,
  `NVWRCH` and the vectors it has hooked; the tape OS reads the blocks itself (the CPU sits in the OS's cassette input routines, `&F9xx`
  and `&FAxx`, as the tape advances, 21% to 67% over frames 3000 to 9000), driven by the interrupts. So a shim that answers `*LOAD`
  and `OSFILE` for "the next block" has nothing to answer: this is why the converted disc cannot work, however many files it holds.
* The data is not Moxon's `ELITECO` either: his 19200-byte file differs from the concatenated tape blocks in every byte (the tape's
  blocks are scrambled; his loader is a rewrite from source).
* The tape's blocks: 76 files `ELITEcode` (block numbers 0 to 75, load `&0D73`, exec `&0087`, 256 bytes; the last 19) each with the
  header flag `&C1` ("last block"), then `V1`.
* **Decision:** do not try to translate the blocks into disc files. Instead keep the tape's own data on the card and play it into the
  emulated cassette deck when the title starts ("tape-backed title"): the loader then runs exactly as it does from the tape. First
  check that this works at all on the card machine (MMFS ROM fitted, `*TAPE` then `CHAIN ""`).

### 2026-12-02: tape-backed titles (implemented)

* On the card machine (MMFS fitted) with Elite's tape put in the cassette deck, `*TAPE` then `CHAIN ""` loads Elite completely
  (14000 frames, the title screen and "Load New Commander (Y/N)?"). So the loader needs no help once it has a tape.
* **Design:** a title can be marked `"tape_backed": true` in the catalogue (hand-written, kept on a refresh). Its disc then holds one
  file, `TAPE` (the tape as an uncompressed UEF, 29 KB for Elite), and a `SEQ` that only says `#tape`. When the menu selects the
  title (`?&FC9F`), `Bus::select_title` puts `TAPE` in the cassette deck (and takes it out again at the next selection) and installs no
  shim. The menu starts it with a new kind `T` (`*TAPE`, `CHAIN ""`) or `U` (`*TAPE`, `*RUN ""`), chosen from the first file of the
  tape (`StartKind::TapeChain`/`TapeRun`). Elite's loader then runs as from the tape: same OS tape routines, same interrupts.
* Why not a shim that serves the blocks: see the trace above, there is no filing-system call to answer. Why not Moxon's way (rewrite
  the loader from source): not possible from the tape alone.
* `verify` handles it: `try_title` converts with `convert_tape`, `run_card` types `*TAPE` first, `settle` waits for the deck's tape
  to finish. Result for Elite: tape running, disc running, 96% alike (it ends at the same title screen as the tape).
* Cost: the tape plays at tape speed, so the card run takes about as long as the tape (14000 frames of machine time, 2 minutes of
  host time flat out; in a window at 1x it would be minutes unless the window fast-forwards for a tape as it does elsewhere).

### 2026-12-02: results, and which Elite is on the menu

* From the real menu on a built card (`zz_elite_menu`, menu position 177): tape-backed Elite starts with kind `T`, the tape plays
  through (the OS prints `ELITEcode 4B` as it reads the last block), "Load New Commander (Y/N)?", and `N` (held) reaches the
  commander status screen. Same for Moxon's disc image. `verify`: tape-backed Elite tape `running`, card `running`, 96% alike; Moxon's
  disc image `running` (it is now verified too: `verify_url_discs`).
* Found on the way: the card layout counted every `SEQ` file as one sector; a 24-file title's is four. The 114-sector `TAPE` file
  pushed one disc over the limit ("no room for SEQ: the disk is full"). `layout_card` now uses the real size (test:
  `the_card_layout_counts_the_sectors_a_long_seq_takes`).
* **Decision: Moxon's disc stays the Elite on the menu; the tape-backed Elite is in the catalogue (`tape_backed`, `include: false`).**
  Reasons: Moxon's loads from the card in seconds; the tape-backed one plays a 4.7 minute tape (2 minutes of host time flat out); his is
  closer to what real card hardware could run (the tape deck is an emulator thing). The tape-backed title is verified on every `verify`
  so it cannot rot, and it is the fallback if his disc ever cannot be fetched: set `"include": true` on the tape title (the disc
  image is then dropped by hand with `"include": false` on the `discs` entry, otherwise the menu has Elite twice).
* Tests: `tape_backed` conversion (`convert.rs`), SEQ/menu kinds and layout (`build.rs`), refresh keeps the flag (`catalogue.rs`), the
  deck gets the tape at `select_title` and gives it back (`tests/mmc.rs`, two tests: the card's own tape and a user's).

## Not done / ideas

* Saving and loading commanders: Elite saves to cassette, which on the card is the virtual tape (lost when another title is selected).
  Moxon's disc also loads the cassette version. A real solution would have to put the save on the card.
* A faster tape-backed start (skip the tape's tone and gaps when it is the card's own tape) would make it a practical menu entry.
* Other custom block loaders that only work from a tape could be marked `tape_backed` the same way.
