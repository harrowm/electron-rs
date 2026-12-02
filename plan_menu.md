# plan_menu.md: a games menu and disc images for the Electron

Goal: a utility, in the spirit of the Atom Software Archive's `*MENU`, that takes a collection of
Electron software and produces **a menu program and a series of disc images** (and later an SD-card
layout), keeping a **JSON database** of every title so nothing is fetched or worked out twice, and
recording **how each title is started**, so that changing the menu means changing data.

**Everything is Rust.** No Java, no assembler, no scripts: the tool is a second binary
(`electron-menu`) in this crate, built from the library, tested like the rest, and it uses the
emulator itself as the test rig. (The Atom's build uses a Java generator and beebasm for its menu; those
are described below only to say what we are copying, not what we are using.)

Status: **N1 to N4 built** (section 6); the results of the first run over the Acornsoft tapes are in
section 7.

## 1. What the research found

### 1.1 acornelectron.co.uk: a catalogue, not a source of files

The site ("Acorn Electron World") has professional releases by publisher
(`profs/electron/cats/<publisher>.html`, about 250 publishers; `acornsoft.html` lists 62 titles), with
author, genre, year and playing-instructions links: good **metadata**. It is not a source of files:

* The catalogue pages carry no download links; the icons are "Buy DVD". I found no `.zip`, `.uef` or
  `.ssd` link on Acornsoft, Superior, Alligata, Icon or the public-domain index.
* Disc images can be downloaded only for the few "featured" games; the `featured/` directories are
  forbidden (403), so there is no index.
* Its copyright page allows "fair use" only, and forbids making parts of the site available elsewhere.

So it is used (later, N6) for metadata at most, never bulk-downloaded.

### 1.2 Where the files come from

| Source | Gives | Status |
|---|---|---|
| **Internet Archive, "Acorn Electron TOSEC"** (`archive.org/details/acorn-electron-games-uef`) | `Acorn Electron - Games - [UEF].zip` (10 MB, 725 tapes) and `... [SSD].zip` (1.7 MB, 117 discs), named in the TOSEC scheme `Title (year)(publisher)[flags]` | **Used.** One download, cached, read in place. |
| The Stairway to Hell Electron archive | tape images | The site now answers 403 on its directory listings, and its `beebstuff.uk` mirror (`/f/acorn/STH-UEF/`) holds the **BBC** tapes (`_B`), not Electron ones. Not used. |
| A local folder / the user's own copies | anything | Wanted next (N5): the same code path with a different reader. |
| Acorn Electron World featured downloads | a handful of discs | Collected by hand if ever wanted. |

TOSEC names carry what is needed to choose between copies: `[a]` alternate, `[h]` hack, `[b]` bad
dump, `[cr]` cracked. The tool takes the plainest copy of each title.

### 1.3 What the Atom's menu does (and what we copy)

From hoglet67/AtomSoftwareArchive: one spreadsheet is the source of truth
(`catalog/AtomSoftwareCatalog.csv`: `Index, Updated, ShortPub, Publisher, Chunk, Title, Genre, Author,
Directory, Boot Address, To Run, Notes, Filenames, Status, Collection, 32K RAM, FP ROM, Documentation
Link`); a generator turns it into binary tables (`MENUDAT` title records plus string tables, `SORTDAT`
pointer tables sorted by title, publisher, genre, collection: `docs/MenuDataFormat.txt`); and a generic
menu program reads the tables. `To Run` is the literal text to type to start a title, `Status` says
whether it works. We copy that **separation** and those two ideas (a literal start command; a recorded
status), with a JSON catalogue in place of the spreadsheet.

## 2. Design

```
archive (zip of .uef)  --scan-->  catalogue/acornsoft.json  --verify-->  (results in the catalogue)
                                                           --build-->    menu-out/acornsoft1.ssd ...
```

* **`scan`**: read the archive, keep the titles by one company (default Acornsoft; a title counts if the
  company is among its publishers, so Superior Software re-releases credited to Acornsoft are in),
  choose the best copy of each, read the files off its tape, work out how it would start from a disc.
* **`verify`**: for every title not yet tried, (1) play the **tape** in the emulator exactly as the inlay
  says (`CHAIN ""`) and (2) make a **disc** from the tape's files and start that on a Plus 3 with the DFS
  (the DFS-first machine). Record what happened. Runs in parallel; results are kept while the source
  file is unchanged.
* **`build`**: put the titles that worked on a series of `.ssd` discs, each with the menu and its share
  of the titles, each title in its own DFS directory.
* **`list`**, **`all`**.

### 2.1 The database (`catalogue/<company>.json`)

Deterministic, sorted, pretty-printed (readable diffs). Per title: `id`, `title`, `year`, `publishers`,
`source` (archive, entry path, a fingerprint, TOSEC flags), `tape_files` (name, load, exec, length),
`start` (`{"kind": "chain"|"run", "file": "..."}`, the equivalent of the Atom's `To Run`), `problems`
(what stands in the way of a disc version, in words), `tape_result` and `disc_result`
(`running` / `waiting` / `stopped` + the screen text / `blank`), and two **hand-written** fields that a
refresh never overwrites: `notes`, `include` (force a title on or off the menu) and `tape_backed` (keep the title as its tape, see `plan_elite.md`).

### 2.2 How a title is started

The tape is the reference: the inlay instruction is `CHAIN ""`. For the disc the tool reads the tape's
file list, names the files for DFS (7 characters; blank, long and repeated names are changed, and each
change is recorded in `problems`), picks the first file, and starts it with `CHAIN "name"` if it looks
like BASIC (a CR, a line number below &80, a line length of at least 4) or `*RUN name` otherwise. It is
then **tried**; only what runs goes on the menu. Hand overrides (`include`, later a hand-set `start`)
cover the rest. Tape loaders that read "the next file" by blank name, custom block loaders (Elite has 78
one-block "files") and anything that loads below `&1D00` (where DFS leaves memory free; the `problems`
list says so) are the expected failures.

### 2.3 The menu program

A BBC BASIC program, typed in by `*EXEC !BOOT` (the disc's boot option is 3), so no tokeniser or assembler
is needed. It reads `DATA` lines (title, year, disc, directory, `C`hain or `R`un, file), shows 20 titles
a page in MODE 6, moves with the cursor keys, and on Return does `*DIR x` then `CHAIN` or `*RUN`. Every
disc carries the whole list; a title on another disc asks for that disc by number. The record layout
mirrors the Atom's (a start command, a collection) so a 6502 menu reading binary tables can replace it
later (N8) without changing the catalogue.

### 2.4 Discs

DFS holds 31 files and about 200 K a side, so the titles are laid out first-fit in order: a new disc
when files, sectors or the 26 directory letters run out, 24 sectors kept for the menu. `DiskImage` gained
directories (`add_file_in`), titles, boot options and free space for this.

## 3. Milestones

| # | Milestone | State |
|---|---|---|
| N0 | Rust only; plan; `--dfs` and DFS reading (needed to run discs) | done |
| N1 | Catalogue + TOSEC reader + cache | **done** |
| N2 | Start analysis (BASIC or machine code, naming, problems) | **done** |
| N3 | Test by running (tape and disc, on the emulator) | **done** |
| N4 | Menu program and disc series | **done** |
| N5 | A local-folder source (any folder of `.uef`/`.ssd`) and the SSD collection as a second source: prefer a real disc to a tape conversion | to do |
| N6 | Genre, author, year from acornelectron.co.uk publisher pages (metadata only, cached) | to do |
| N7 | SD-card layout (MMFS/GoMMC: a folder of `.ssd` or a `BEEB.MMB`), and the card in the emulator | to do; needs the answer to question 2 |
| N8 | A 6502 menu reading Atom-style tables | to do |

## 4. Risks and limits

* **Rights.** The tool downloads from an archive that publishes the files, keeps them in a local cache,
  and the repository holds the catalogue (facts), not the software.
* **Judging "works".** From outside, a program is "running" if its picture changes (after pressing SPACE
  and RETURN once if it waits), "waiting" if it shows something static, "stopped" if the machine printed
  an error or is back at `>`, "blank" if nothing was drawn. A static title screen and a hung program
  look the same; `--shots` writes a picture of every run so a person can look.
* **Disc size.** One disc holds few titles; the menu asks for the right disc by number.
* **Tape-to-disc conversion** cannot be right for every loader (section 2.2).

## 5. Questions

1. Is the TOSEC collection acceptable as the source, with a local folder next?
2. "SD card format": MMFS/GoMMC (`.ssd` files or `BEEB.MMB`)? Should the emulator learn to read one?
3. Is a BASIC menu fine for now, with the 6502 one later?

## 6. Progress log

* **Tape block parsing was wrong by two bytes.** `TapeImage::catalogue` skipped the 2-byte header CRC,
  so it re-synchronised on the next `*` and, when a CRC byte was `&2A`, invented files; the first
  archive title with such a CRC (3D Dotty) showed it. Now one `files()` parser with `HEADER_SIZE = 19`,
  and `catalogue()` is built on it.
* **DFS directories.** `CatalogueEntry` has a `directory`; `add_file_in`, `set_title`,
  `set_boot_option`, `free_sectors` were added.
* **BASIC detection** is by shape (CR, line number, line length), not by the `&FF` ending: Boxer's
  tape has no ending and is still BASIC.
* **No Java, no beebasm.** The menu is BASIC text `*EXEC`ed from `!BOOT`.
* The module is `src/menu/` (`tosec`, `source`, `convert`, `catalogue`, `build`, `verify`, `cli`); the
  binary `src/bin/electron-menu.rs` is a thin `main`.

## 7. Results: Acornsoft

First full run over the TOSEC Electron tapes (`electron-menu all`, 57 Acornsoft titles, the plainest copy
of each; "Acornsoft" anywhere in the publisher list, so Superior Software re-releases are in):

* **Tapes: 57 of 57 load and run in the emulator** with `CHAIN ""` (52 show a moving picture, 5 sit at
  a title screen). The emulator, the tape player and the OS tape loader all work on real commercial
  tapes, including Elite's 78-block custom loader and the Superior Software loaders.
* **Discs made from the tapes: 23 stop at an error, 23 run, 11 sit at a static picture.** Judged against
  the tape (does the disc end up looking like the tape's final picture?) **10 are clearly right**
  (Acornsoft Meteors, Planetoid, Maze, Monsters, Word Hunt, Word Sequencing, the three Grandmaster quizzes
  and Master Break, though the quizzes and Master Break have more than 24 files and were cut short), and
  Arcadians was added by hand (its disc shows the game's own high-score table). The other 46 are left off
  the menu and the catalogue says why.
* **Why discs fail (first guess; corrected below).** Of the 23 that stop, 15 have a second file with **no name** on the tape ("the next
  file"): the loader asks the tape system for a nameless file, which the disc filing system calls a
  "Bad name" (Chess, Hopper, Boxer, Reversi, Snapper, Castle of Riddles ...). The rest are a name that had
  to change (3D Dotty, Joust, Snooker, Tree of Knowledge ...), Elite's custom loader, and a few that load
  below `&1D00`. A tape-to-disc converter cannot fix these without patching each loader (a future step:
  rewrite the loader's `*LOAD ""`/`*RUN ""` to the new names).
* **"Running" is optimistic.** The Superior Software loaders show an animated "presents" screen while a
  stuck loader looks the same; the comparison with the tape catches most of those (Camelot, Ballistix,
  Sim City ... score 0 to 6 against their tapes). A game that waits for a key ("Castle of Riddles"
  asks `I` or `S`) is "waiting", and is judged by what pressing SPACE and RETURN does.
* The **menu discs**: 11 titles on 6 discs (`electron-menu build`); booted on the real DFS the menu lists
  them with their disc numbers, and Return starts a title (Acornsoft Meteors shown).

What this says about "a menu for all Acornsoft programs": all 57 are **runnable from tape in the
emulator**, and the catalogue records how (`CHAIN ""`). A disc menu for *all* of them needs loader
patching (or the originals on disc); the disc menu is complete for the 11 that convert cleanly.

Next: patch the nameless-file loaders (the largest single block, 15 titles), use the SSD collection for
the Acornsoft titles that exist as real discs (N5), and let the emulator itself play a title from the
menu (insert the right tape and type the start command), which makes the tape results usable directly.

### 7.1 The loader trace (`electron-menu trace`)

Every tape was played again with the OS filing calls (`OSFILE`, `OSFIND`, `OSCLI`) recorded as they were made
(`Title::loader_calls`, in the catalogue). What the 57 loaders really ask for:

* **31 titles ask for a nameless file at least once after the first; 26 ask only for names.** My earlier
  "15 titles" came from looking at the tape's file names, not at what the loaders do; the trace is the better
  measure and shows it affects twice as many, including many Superior Software titles that had been counted
  as "running" (they were stuck at their loader screen, as their 0 to 6% similarity said).
* **The nameless requests come in four forms**, all visible in the trace:
  1. `CHAIN ""` or `LOAD ""` inside the loader (`OSFILE load ... ""`), the commonest (Ballistix, Camelot,
     Firetrack, Perplexity, Qwak ...): "load the next BASIC program".
  2. `*/` or a bare `*RUN` / `*LOAD` (Chess, Draughts, Reversi, Snapper, Starship Command, Killer Gorilla,
     Cosmic Camouflage ...): "run/load the next file".
  3. `*KEY0CHAIN""|M` (Paul Daniel's Magic Show): a function key defined to chain the next file.
  4. `*TAPE` (Exile, Pipeline, Master Break): the loader switches to the tape filing system on purpose.
* **Most other requests are named**, and are fine on a disc when the converted name matches: `*LOAD SCREEN 5800`,
  `*RUN R.MONIUM`, `*LO.STIX`, `*L.M/C 5240`.
* **Rewriting the loaders was tried and dropped.** Patching BASIC text fixed six titles (Chess, Draughts,
  Reversi, Snapper, Starship Command, Tree of Knowledge) but could not reach the loaders that issue the request from
  machine code built at run time (Boxer, Hopper, Go ...: the string `/|M` is not in the file), and every title would
  have needed its own analysis. The code was deleted in favour of the shim below.

### 7.2 The tape-on-disc shim (replaces patching)

`machine/tapeshim.rs`, called from `Electron::shim_hook` just before the CPU enters `OSFILE`, `OSFIND`, `OSCLI`
(and, to keep the disc filing system selected, the other filing-system entry points):

* **A title's `SEQ` file** (written by the builder on each title's disc) lists its files in tape order with the
  names they had on the tape, a carriage-return name written `|M`. The menu mounts the title with `*DIN 0 n` and
  writes `n` to `&FC9F` (part of the emulation, not of an Electron); the emulator reads the disc's `SEQ` and
  switches the shim on. Reset, or the menu disc, switches it off.
* **What it answers as a tape would:** a blank name, `*/`, a bare `*RUN` or `*LOAD` becomes the next file after the
  last one read; a tape name becomes its disc name (and moves the position); `*TAPE` becomes `*DISC`; the tape
  options `*OPT 0`, `2`, `3` (which a disc refuses with "Bad option", sending a loader to an error handler that
  loops) do nothing.
* **It keeps the disc filing system selected.** Superior Software's loader has a machine-code routine that writes
  the tape's `FILEV` (`&F1D6`) back, like `*TAPE`, without a command or an `OSBYTE`; the next load went to the
  tape ("Searching"). At selection the shim remembers the vectors at `&212` to `&21F` and puts them back before
  each filing-system call.
* **Rewritten text** goes to padding at the end of the OS ROM (`&FB80`, 138 spare bytes), which the program reads
  as ROM; the shim changes the registers or the `OSFILE` parameter block to point at it.
* **Limit: it exists only in the emulator.** A real Electron with a real card has no such layer; a 6502 version
  would need sideways-RAM vector plumbing that has not been worked out.

**First result with the shim (57 Acornsoft titles, started from an SD card):** 41 running, 7 waiting at a title screen,
6 blank, 3 stopped; **37 end up looking like their own tape (similarity 40% or more) and are on the menu** (15 before
the shim); 11 more ran with a different final picture, kept off the menu except Arcadians, which was checked by
eye. Still failing: Exile and Galaforce 2 ("Bad name": a name the shim does not recognise), Number Gulper ("Bad
program"), and six that draw nothing (Elite among them: 78 one-block files read by a custom loader).

### 7.3 Going through the failures (`electron-menu why TITLE`)

`why` starts one title from the card and prints its files, every filing-system call, what it printed, the CPU
position and the screen. Two causes covered most of what was left:

* **A tape-loading check (about a dozen Acornsoft titles: Castle of Riddles, Go, Telemark, Magic Mushrooms,
  Philosopher's Quest, Crazy Tracer, Sphinx Adventure, Stokmark, Boxer, Hopper ...).** Found by running the
  tape and the card side by side and comparing the program counter: they agreed for 269 steps after the game's
  start (`&606E`) and diverged at a `BEQ` that tests a value built from `OSBYTE &C8` (the break effects setting,
  kept at `&258`): the routine reads the old value back and crashes the machine (wipes memory, jumps through the
  reset vector) unless it is 3. **The tape filing system sets it to 3 while it loads**, so the game checks that it
  was loaded from a tape. Fix: a request the shim answers as a tape's sets `&258` to 3.
* **Names with high-bit characters (Exile, Galaforce 2: `Game` then `&BB &7F`).** Tape names were decoded as
  UTF-8 text, turning those bytes into replacement characters, so the shim could not match the request. Names are
  now one character per byte.
* **A better oracle.** The picture alone said "different" for games caught at different moments of their attract
  mode. The verifier now also compares RAM from `&0E00` at the end of the tape run and the disc run (bytes that
  are non-zero in either): a loaded game and a stuck loader give very different memory. A title passes if either
  the RAM (70% or more) or the picture (40% or more) matches.

**Result: 51 of 57 titles pass and are on the menu.** Still failing: Elite (a custom loader reading 78
one-block files), Camelot (loads a file into the stack page `&100`, which probably overwrites MMFS's own stack:
the shim may need to do that load itself), Number Gulper ("Bad program" after loading a BASIC program), Juggle
Puzzle, Peeko-Computer and Repton Infinity (not yet understood).

### 7.4 The rest of the Acornsoft titles, Elite, A&F, and discs in preference to tapes

* **55 of the 57 Acornsoft tapes pass by themselves** after four more shim fixes found with `electron-menu why`:
  * a second request for the same name takes the next file of that name (a tape only goes forward: Peeko-Computer
    reloaded itself, Juggle Puzzle has five files called JUG);
  * **a loader that times its own load** (Number Gulper sets an interval timer and an event handler, loads, and
    decrypts with whether the timer went off): when the program has an event handler in RAM the shim holds the CPU on
    a `JMP` to itself for the time the tape would take (5 s of leader, 1200 baud, a 21-byte header a block), with
    interrupts running; the window goes flat out while it waits, as it does for a tape;
  * a vector that points into RAM is a program's own wrapper and is left alone (only vectors pointing into ROM are put
    back);
  * **a load into the stack page** (Camelot's `*LOAD QUEST21 100`): the card's filing system needs that page, so the
    shim does that load itself, and then every `*LOAD` and `*RUN` that follows.
* **Elite cannot be done from its tape**: it is 76 one-block files named `ELITEcode` read by a custom loader. Elite is
  on the card from a **disc image** instead: `elite.bbcelite.com/versions/elite/elite-electron-ib-acornsoft.ssd` (Mark
  Moxon's site, built from Ian Bell's Acornsoft UEF). The catalogue now has `discs`: disc images put on the card as
  they are, fetched once; the menu boots them with `*DBOOT n`. Saving a commander still goes to cassette: the disc loads
  the cassette version.
* **A disc from the TOSEC collection is used in preference to a tape** of the same game, once it has been booted from the
  card and run (`DiscTitle::disc_result`). The same game is recognised by a key (letters and digits, without a leading
  `Acornsoft` or `Electron`: `Electron Meteors` is `Acornsoft Meteors`). 16 of the 60 titles use a disc.
* **One catalogue for several publishers** (`catalogue/electron.json`; `--company` repeats; default Acornsoft and
  A&F). **A&F**: Chuckie Egg, Cylon Attack, Kamikaze are in TOSEC for the Electron (the rest of A&F's catalogue is
  Atom or BBC). All run; Chuckie Egg was included by hand (its tape and disc show the game's demo mode on different
  levels).
* **Result: 60 titles on the card** (44 from tapes, 16 from discs, including Elite).

### 7.5 Every publisher in the collection

* The menu is now a data-driven program (`card_menu_program`): `TITLES` (80-byte records), `BYPUB` and `BYYEAR`
  (record numbers in the other orders) are files on the menu disc and the program reads a page at a time with
  `OSGBPB`, so the number of titles is not limited by BASIC's memory. **C** changes the column (publisher, year, size,
  tape or disc), **S** the order (title, publisher, year), the arrow keys move and turn pages, RETURN starts a title.
* **Tape titles are packed several to a disc**, each in a directory of its own (`A`..`Z`), biggest first, because an MMB
  holds only 510 discs. The menu writes the directory letter (`&FC9E`) and a 16-bit disc number (`&FC9D`/`&FC9F`) to the
  emulator, which finds that title's `SEQ` in that directory (see `Bus::select_title`). Disc images stay one per disc.
* `electron-menu scan --all` takes every publisher in the TOSEC tape and disc collections. A title is filed under the
  **first** publisher named (a joint release is on the menu once; `-` is "Unknown").
* A title goes on the menu when it **runs from the card** (or is blank exactly as its tape was, 70% alike). How much it
  looks like the tape is only a hint: games with random demos, and tapes our emulator cannot judge, differ from their own
  tape without being wrong.
* Disc names use only characters the keyboard can type (the verifier types `CHAIN "NAME"`).
* **Result:** 616 tapes and 109 disc images in the collection; 561 tapes run from the card, 101 of 109 disc images;
  about 560 titles on the card (a disc replaces its tape).
* **What is left (55 tapes, 8 discs)** is mostly individual loaders: a copy-protected tape whose headers hold junk
  (Beach-Head), loaders that need a file at an address the filing system uses, `*KEY` macros (Ransack), games that
  ask for a code from the box (A Question of Sport waits, so is on the menu), and "Bad program" after a machine-code
  loader overwrites the BASIC that called it (Felix, Robico, Potter Programs). Each is looked at with
  `electron-menu why TITLE`.
* **Bad dumps (`[b]`) are left out of the process altogether** (scan, verify, menu), tapes and discs: they are damaged
  or incomplete copies. 38 tapes and 4 disc images went; a game with a good copy elsewhere (a disc) is unaffected.
* **Spooksville's disc image is turned off by hand**: after its title screen it asks for a tape (`Press PLAY`); its tape
  version is used instead. `include: false` on a disc title does this.

### 7.6 The tape loaders, one by one (what was wrong and what fixed it)

Of 578 tapes (bad dumps left out), 564 run from the card; 14 do not. Found with `electron-menu why TITLE` (the calls a title
makes, what it printed, where the CPU is) and by watching memory and the CPU from a small test program:

* **The OS's ROM table zeroed** (`?&2A1..&2B0=0`, to keep disc ROMs out of a tape load): the OS then finds no command in
  MMFS. The shim keeps a copy and puts it back (F-14 Tomcat, US Drag Racing).
* **The OS's extended vector table overwritten**: the OS finds the ROM behind a filing-system vector in a table at
  `&D9D` in main RAM, which a tape program may load over (`&D00` is free on a tape machine). The shim keeps a copy and
  the dispatcher (`&FF67`) reads that (fourteen titles).
* **A BASIC program saved as several tape files**: pieces that do not end with `0D FF` are joined (Backgammon).
* **Quoted names with no space before the address** (`*L. ""0C00`) and **`*RUN` through the filing-system vector** (`FSCV`,
  `A=4`) rather than `OSCLI` (Heathrow ATC, Quest, Ransack, Swag!, Froot Raid).
* **`OSBYTE &8B` (`*OPT`) for the tape's options**: MMFS says "Bad option"; the shim ignores options 0, 2 and 3
  (Warehouse). It is the standard call for filing-system options, not copy protection.
* **Watford DFS `*MRUN`/`*MLOAD`** (disc images made for that DFS): answered as `*RUN`/`*LOAD` (Mineshaft).
* **A check of the tape header's four spare bytes** (`&3CB`, "Dyna"): they are carried in the `SEQ` file and written back
  when the file is asked for (Lemming Syndrome).
* **Slow loads**: a game that loads 100 KB through the bit-banged port takes minutes of machine time; the verifier waits
  while the card is being read (Trek II).
* **The verifier's own mistakes**: it called a game's story text an error ("Bad Bertha", "major mistakes"), and could not
  type `_` in a name.

Still not running (14): Astroplumber, Beach-Head, Bomber Baron, Cylon Invasion, Druids Circle, Hobgoblin, The Ket
Trilogy Part 1, The Last Ninja, Last Ninja 2, Mikie, Millionaire, Night World, Pinball Arcade, The Staff of Law. Several
end with a blank screen after a long load, or an error with no message (a bad line from a BASIC program that expects
memory left as a tape machine leaves it). They are listed in the catalogue with what each did.

* **Later fixes (7.6 continued):** a program running from RAM has the language ROM paged in (MMFS's `*RUN` left its own ROM
  selected; Beach-Head and Mikie call into BASIC ROM), junk in the high bits of a tape address becomes `&FFFFxxxx`, and the
  verifier waits for a game to show a picture (Cylon Invasion). **Now 563 of 578 tapes run; 15 do not.**
* **Open regression:** Star Wars passed in the first full run and now stops with `Not found at line 190` (it asks for a file
  `STARscr` that is not on the tape, after `*SHADOW 1`). It is not the language-ROM change (it fails the same with that
  switched off). A random sample of 60 passing titles was re-checked after the latest changes: 59 still pass, Star Wars is
  the one that does not. Look at it first next time.

**Star Wars regression: found and fixed.** `join_pieces` (added for Backgammon) joined any
BASIC file to a following file at the same addresses, so STARW swallowed STARscr (the
screen data) and the loader's `*L.STARscr` found nothing. Pieces are now joined only
when their tape names match (ignoring a leading `*`, as in Backgammon's BCKG, *BCKG,
BCKG). Star Wars runs again (93% like the tape).

**Staff of Law and Astroplumber fixed (two more causes).**
* The Plus 1 ROM keeps a pointer to its workspace at `&D6C`/`&D6D`, in the page a tape program may fill with data
  (Staff of Law loads its story text there). The Plus 1's service call (`&15`) then wrote through the garbage pointer
  into the program, which BASIC reported as "Bad program". The shim keeps the pointer from when the title was chosen
  and swaps it in while the Plus 1 ROM answers a service call, giving the program its own bytes back on return.
* The tape OS leaves the name of the file it last read at `&3B2` (padding included). Astroplumber's loader ends with
  `JMP (&3B7)`, which lands on the two spaces of its tape name `ASTRO  ` (`&2020`), where its code is. The SEQ file
  trims names, so a `#padded` line carries the name as the tape had it, and the shim writes it at `&3B2`.
* The Plus 1 ROM's own variables are `&D68`-`&D6F` (not just the pointer): Night World keeps its BASIC program at
  `PAGE=&D00`, and the Plus 1 changed one program byte at `&D68` when a `*FX` was passed to the ROMs (`B$` became
  `\x02$`: "No such variable"). The shim now keeps the Plus 1's eight bytes as its own state and swaps them in
  for its service calls (Night World runs, 99% like the tape).
* Both run from the card now (98% and 99% like the tape). Still failing: Druids Circle, Hobgoblin,
  Ket Trilogy Part 1, The Last Ninja, Last Ninja 2, Pinball Arcade (and Bomber Baron, Millionaire not yet diagnosed).

**Hobgoblin and Ket Trilogy Part 1 fixed; Druids Circle and Pinball Arcade pass after the Plus 1 fixes.**
* The tape OS keeps the header of the block it read last at `&3BE` (load, then exec, four bytes each). Hobgoblin's loader
  ends with `JMP (&3C2)` to start the program it has just loaded. The shim writes the last file's load and exec there.
* `*LOAD NAME` on the card makes MMFS call OSFILE for the same file, which the shim took for a second request: with
  three tape files all called `PAGEBC` the second call gave the second one (Ket Trilogy). A command the shim has just
  answered now remembers the disc name, and the OSFILE for that name is let through without moving on.
* The 74 titles with a repeated tape name were re-verified after that change: all still run except Bomber Baron (its
  tape fails too) and Ransack (never on the menu: its tape stops at "Locked", it needs `*RUN` and not `CHAIN ""`).
* Where it stands: 532 tapes run from the card (the three that end blank but look like the tape, 74% to 100%, are
  counted). Not running: The Last Ninja and Last Ninja 2 (blank after the load screen). Millionaire and Bomber Baron
  fail on the tape itself.

**Quest for Freedom: `*OPT 0` is the card's.** The shim made `OSBYTE &8B` with X = 0, 2 or 3 do nothing; but option 0
(messages) is valid on the card, and Quest for Freedom's loader (`*OPT` then OSBYTE &8B X=0) went wrong without it. Only 2 and 3
(the tape's error handling and block gap) are skipped now. Quest runs again (99% like the tape).

**Warning: the catalogue's stored results are not all current.** `verify` only runs titles it has no result for, so a title
that passed once keeps its result however much the shim changes later. Re-checking after these changes found two stale
passes: Quest for Freedom (fixed above) and **Warehouse**, which fails from the card at the current code (it ends with an error at
line 170 after a key is pressed: BASIC calls `&5A8`, where nothing is, after an interrupt returns into BASIC's ROM; it passed
when OSBYTE &8B was handled, commit `ee652c2`). Not yet bisected. A full re-verify (about 2 hours) would show how many other
titles are stale.

**The Last Ninja and Last Ninja 2: what is known.** Both load their loading screen (`*LOAD` of `LOADSCR`, 10240 bytes at `&5800`) and then the
CPU runs in ROM slot 0, which is empty (it reads `&8F`: the CPU executes `SAX` over and over in `&8F00`-`&9000`), with `&F4` still saying
slot 14. The game turns the keyboard off (`*FX178,0`). The OS interrupt routine clears the interrupt with a write of `&10` to `FE05`,
which pages ROM 0 in when a slot from 12 to 15 is selected, and puts the ROM back only in the keyboard scan, which the game has
switched off. An interrupt that lands inside MMFS (ROM 14) therefore leaves ROM 0 paged in. Ransack and Warehouse show the same
signs (a return into the wrong ROM after an interrupt). Putting the ROM back at the `RTI` of any interrupt taken with the shim on
worked as intended (traced) but changed none of the four results, so it is not the whole story and was not kept. Not yet found: what
sends the CPU into `&8Fxx` after that. Next step: step the real run (not through `Rig::frames`, whose results differ from a plain
`step` loop in these traces) and find the first `RTI`/`RTS` that lands outside the interrupted routine.

**The Last Ninja and Last Ninja 2 run (and Warehouse stops erroring): the ROM an interrupt pages out is put back.** The OS clears an
interrupt with a write of `&10` to `FE05`, which pages ROM 0 (empty) in when a slot from 12 to 15 is selected, and puts the ROM back only in the
keyboard scan. The Last Ninja turns the keyboard off (`*FX178,0`), so an interrupt that landed inside MMFS (ROM 14), say during the
10 KB `*LOAD` of the loading screen, left ROM 0 paged in and the CPU ran off through the empty ROM. With the shim on, the emulator now notes
the ROM selected when an interrupt is taken and pages it back at the first `RTI`. (An earlier try of the same fix showed no effect because the
verifier's own frame loop (`Rig::frame`) steps the CPU directly and so did not see interrupts: it calls `note_interrupt` now.)
Re-verified: both Ninjas run (97% and 99% like the tape), Warehouse now waits at its menu, and 40 random passing titles plus Mikie,
Beach-Head, Quest for Freedom, Star Wars, Night World, Astroplumber, Staff of Law, Hobgoblin and Ket Trilogy all still run. Ransack
still jams (separate cause).

**Ransack now runs from the card.** The language-ROM paging also rewrote the OS's copy of the ROM number (`&F4`) while a game's interrupt
handler in RAM ran inside MMFS; the `RTI` fix put the ROM back but not `&F4`, so the next OS keyboard call made from MMFS paged BASIC in
and MMFS's `RTS` landed in the middle of a BASIC instruction. The paging is now skipped while an interrupt is being handled, and `&F4`
is restored at the `RTI`. Re-verified: 40 random passes and the earlier troubled titles still run. **New stale result found: Psycastria**
fails from the card (its BASIC loader is overwritten by `THE-GAME` loading at `&900` and BASIC resumes in the wreck: "at line 120"); it
fails the same at the previous commit, so it is not from this change. Spaceman Sid and Tarzan Boy fail on the tape itself.

**Full re-verify (overnight, 2026-12-02).** Every card result was cleared and run again. 12 titles went from working to not working;
8 were caused by the `&F4` write at the `RTI` (added in c234554): Circus, Football Manager, Mexico 86 Qualifiers, Dracula Island v1.1,
The Banished Prince, Uranians and Subway Vigilante (Ransack still runs without it: paging is already skipped during an interrupt). The write is
removed. The other 5 fail the same at f505444, so their old results were stale: Pengwyn (blank), BBC Video Fruit Machine and Tennis
(stop at a BASIC prompt), Condition Red (Syntax error while loading), Sphere of Destiny (garbage text at line 140). Overdrive and
Terrormolinos went from blank to running. Disc images unchanged (Elite untried).

**The tape OS header buffer, in full.** Three of the five stale failures were programs that read the buffer the tape OS keeps at `&3BE`
to `&3CE`, which the shim filled only in part: Sphere of Destiny's `S.O.D.` decrypts itself with `&3C1 EOR &3C3` (the high bytes of
`&FFFF3000`, which were 0); Tennis's `CODE` tests `&3CA` (the last block's flags, `&81`) and otherwise jumps to the OS reset (it looked like
a BREAK); the Video Fruit Machine needed the same. The shim now writes the full 32-bit load and exec addresses (the top bits come from the
disc catalogue: both bits 16 and 17 set means `&FFFF`) and the last block's number, length and flags (`#block` line in the `SEQ` file, from
`TapeFileData::last_block`). Sphere of Destiny now waits like its tape, Tennis reaches its name prompt, the Fruit Machine runs. Re-verified
90 titles (80 random and the header-buffer ones: Hobgoblin, Astroplumber, Ket Trilogy, both Last Ninjas...) with no change for the worse.
Still not working: Pengwyn (both pictures are black and 97% of RAM is the same: the verifier's blank check, not the disc) and Condition Red
(its tape fails the same: its loader prints a harmless "Syntax error" and goes on to "Press SPACE", which the error detector reads as a stop).

**Tape-backed titles (Elite).** A title with `"tape_backed": true` is stored on the card as its own tape: one file `TAPE` (a UEF) and a
`SEQ` that says `#tape`. `Bus::select_title` puts the tape in the cassette deck and installs no shim; the menu starts it with kind `T`
or `U` (`*TAPE`, then `CHAIN ""` or `*RUN ""`). This is for a tape whose loader reads its blocks with the cassette OS itself, which no
disc can answer (Elite's 76 `ELITEcode` blocks; see `plan_elite.md` for the trace). Elite from its tape: tape running, card running,
96% like the tape. `verify` also runs the disc images given by an address now (Moxon's Elite: running); the card layout counts the
real size of every title's `SEQ` (a long one is several sectors; it was counted as one, which a 114-sector title exposed as a full disc).
