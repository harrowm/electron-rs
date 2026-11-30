# plan_menu.md: a games menu and disc image for the Electron

Goal: a utility, like the one the Atom Software Archive has, that builds a menu program and disc
images (SSD, and an SD-card layout) from a catalogue of Electron software, keeping a small database of
every title looked at so nothing is downloaded twice, and recording **how each title is started** in the
same shape the Atom's `*MENU` uses, so changing the menu is a matter of editing data.

Status: **plan only; nothing built.** Written after reading the Atom archive's build, the Atom's menu data
format, and the acornelectron.co.uk site. Section 1 has a finding that changes the original idea, so read
that first.

## 1. What the research found

### 1.1 acornelectron.co.uk is a good catalogue but not a download source

The site ("Acorn Electron World", by Dave E) is organised like this:

| Page | What it is |
|---|---|
| `profs/electron/top_lvl.html` | Professional releases: a list of about 250 publishers, each linking to `profs/electron/cats/<publisher>.html` (for example `acornsoft.html`, 228 KB, 62 titles) |
| `pdworld/electron/top_lvl.html` | Public-domain and amateur software, same shape (`pdworld/electron/cats/*.html`) |
| `info/electron/<publisher>/<Title>.html` | Playing instructions per title |
| `c-featured.html` | The "featured" games, the only ones with free disc downloads |

A publisher page has one `<section id="Title_1001">` per game, with: game type(s), author(s), release
date, "stated compatibility", "original release format(s)", cover and screenshot images, and links to the
info page. That is excellent **metadata** (publisher, title, genre, author, year, format).

But it is **not a source of files**:

* The catalogue pages carry no download links. For every title except the "featured" ones, the download
  icons are "Buy DVD" links to `c-dvd.html`. I checked Acornsoft, Superior, Alligata, Icon and the
  public-domain index: zero `.zip` / `.uef` / `.ssd` links between them.
* The FAQ says disc images (DFS or ADFS "1D00") can be downloaded only for featured games. The featured page
  states that you "cannot download them from the main catalogues", and the one featured download I
  tested (`featured/archive/acornsoft_ib/DFS/I-Do.zip`, linked from the home page's "Featured Game" box)
  does download (HTTP 200, 27 KB), but the `featured/` directories are forbidden (403), so there is no
  index to crawl; the featured list has to be collected by hand.
* The site's copyright page: use is "fair use" only; "making all or parts of the site available to or via
  the internet ... is strictly prohibited"; the additions to every download except tape/UEF images are
  the site owner's copyright. Pages are PHP/database driven and were last updated in 2019.

So the original idea (choose a section such as professional games, pick a publisher such as Acornsoft,
walk each title, download the DFS/ADFS/tape version) works for the **walking** but not the
**downloading**. I will not build a crawler that bulk-fetches files the site only sells; that would be
against its stated terms, and it would not work anyway because the links are not there.

### 1.2 Where the files can come from

The tool will take files from pluggable **sources**; the catalogue and the files are separate concerns.

| Source | Gives | Notes |
|---|---|---|
| **A local folder** (the user's own downloads, their DVD, or the files they have) | any of SSD/DSD, ADF, UEF | Always works, no network, nothing to ask permission for. Must be the first source built. |
| **Stairway to Hell UEF archive** (mirrored at `beebstuff.uk/f/acorn/STH-UEF/`, plain directory listings, one folder per publisher: `Acornsoft/`, `Superior/`, ...) | tape images (`.uef`), several versions per title, names like `Monsters-v3.2_B.uef` (a trailing `_B` or `_E` appears to say BBC or Electron: to check) | Directory listings are machine-readable. Whether the maintainers are happy for a tool to fetch from it must be checked, and the tool should fetch slowly, one file at a time, and keep what it gets. |
| **Acorn Electron World featured games** | DFS/ADFS/tape zips for a short list | Allowed by the site for individual download; the list has to be built by hand (page by page) because there is no index. Low value; later. |
| **8BS and others** | disc images | Not looked at yet. |

Decision requested: which of these do you want built first. My recommendation is the local folder plus the
Stairway to Hell listing, with acornelectron.co.uk used for **metadata only** (and cached, politely).

### 1.3 How the Atom's menu works (what we are copying)

Taken from hoglet67/AtomSoftwareArchive:

* **One spreadsheet is the source of truth**: `catalog/AtomSoftwareCatalog.csv`, one row per title.
  Columns: `Index, Updated, ShortPub, Publisher, Chunk, Title, Genre, Author (if known), Directory,
  Boot Address, To Run, Notes, Filenames, Status, Collection, 32K RAM, FP ROM, Documentation Link`.
  `To Run` is the literal typed command(s), for example `CH."CYLONATT"` or two lines,
  `*LOAD ADV1P` then `*RUN ADV1D`. `Directory` says where the files are; `Boot Address` records where
  it starts; `Status` says whether it works.
* A Java tool (`java/atommenu`, run by `menu/build.sh`) turns the CSV into binary data files and writes a
  boot loader: `MNU/MENUDAT` (title records plus string tables) and `MNU/SORTDAT` (pointer tables that
  sort the titles by title, publisher, genre and collection). The menu program itself
  (`menu/menu_*.asm`, assembled with beebasm) is generic: it only reads those tables.
  `docs/MenuDataFormat.txt` documents the records: a title record is a run index, genre id, publisher id,
  optional collection ids, then the title string.
* The tool also packs per-title folders, and a "run index" selects what to type to start the title.

The lesson to copy is the **separation**: a flat, human-editable catalogue; a generator; a small generic
menu program. Editing the menu then means editing a row and re-running the generator.

## 2. Design

### 2.1 Pieces

```
catalogue/electron.json     the database (one entry per title; see 2.2) - also the source of truth, kept in git
cache/                      downloaded and fetched files, by source and hash (not in git)
tools: electron-menu (a second binary in this crate, or a workspace member)
  scan     read a source (folder / STH listing / AEW publisher page) and add or update entries
  fetch    download the chosen version of one title or a whole publisher into cache/
  analyse  work out how a title starts (2.4) and record it
  build    write the menu program, its data tables and the .ssd image(s) / SD-card layout
  list     show what is in the database
the menu program: runs on the Electron (see 2.5)
```

It is a Rust program like everything else here, with the same habits: heavy tests, no network in tests
(recorded pages and listings as fixtures, `REQUIRE_TEST_DATA` for the large ones), a coverage floor, and
documented decisions in this file.

### 2.2 The database (JSON, so nothing is fetched twice)

One JSON file, an array of titles, **mirroring the Atom CSV's columns** so a catalogue can be converted to
or from the Atom's format with a trivial script and the Atom's generator ideas carry over:

```json
{
  "id": "acornsoft/arcadians",
  "title": "Arcadians",
  "publisher": "Acornsoft",
  "short_publisher": "ACORNSOFT",
  "chunk": "A. Commercial",            // the menu's top-level grouping (section)
  "genre": "Arcade",
  "author": "Orlando",
  "year": 1983,
  "collection": null,
  "versions": [                         // everything known to exist; the tool picks one
    { "kind": "uef", "source": "sth", "url": "...", "sha256": "...", "cached": "cache/ab/cd...uef",
      "label": "v1.0", "fetched": "2026-12-01" },
    { "kind": "ssd", "source": "folder", "path": "...", "sha256": "..." }
  ],
  "chosen": 0,                          // index into versions, or computed by the preference rule (2.3)
  "start": {                            // how to start it: see 2.4
    "kind": "chain",
    "run": ["CH.\"ARCADIA\""],
    "files": ["ARCADIA", "ARCADI2"],
    "boot_address": null,
    "needs": { "plus1": false, "plus3": true, "ram32k": true, "sideways_ram": false, "mode": null },
    "status": "works",                  // works | partial | broken | untested
    "notes": ""
  },
  "docs": "https://acornelectron.co.uk/info/electron/acornsoft/Arcadians.html",
  "updated": "2026-12-01"
}
```

Rules: the file is written deterministically (sorted, stable formatting) so diffs in git are readable;
`sha256` is the cache key, so re-running never re-downloads a file already held; any field the user edits
by hand is kept when a scan refreshes the entry (machine-found fields are marked, hand-set fields win).

### 2.3 Preferred version

For a title with several versions, the tool picks the best by a configurable rule. Proposed default, with
the reasoning:

1. **DFS disc image (`.ssd`/`.dsd`)**, because it loads fastest and our Plus 3 reads DFS (fixed this
   month), and most software was authored for DFS;
2. **ADFS image**, for the few titles that exist only that way;
3. **tape (`.uef`)**, always possible but slow to load, and it cannot be put on a disc without being
   converted.

Overrides per title (`chosen`), and a global flag (`--prefer tape`) for a tape-only build. Where the
compatibility notes say a version needs something we lack (a cartridge, a specific ROM), skip it.

### 2.4 Working out how to start a program

This is the important new capability. The plan is **layered**, because no single method is reliable:

1. **From the disc**: read the `!BOOT` file (the disc's boot option is in the catalogue sector). If the
   option is 2 (`*RUN`) or 3 (`*EXEC`), `!BOOT`'s contents are the answer; otherwise it is `*RUN`
   of the one executable file, or `CHAIN` of the one BASIC file. `DiskImage` already reads catalogues.
2. **From the files**: a file with an execution address is machine code (`*RUN name`); a BASIC file
   (load address `&1900`/`&1D00`/`&E00`, exec address matching) is `CHAIN "name"`. A file called
   `LOADER`/`RUNME`/`MENU` wins. The Atom tool uses the same idea (`how_to_start` in atom-rs).
3. **From a tape**: the UEF's first file block gives name, load and execution address, so the same rule
   applies; the standard start is `*TAPE` then `CHAIN ""` or `*RUN ""`.
4. **By running it**: boot the real emulator headlessly (we have one, with a framebuffer and a keyboard
   queue), type the candidate command, run some seconds, and check the screen changed and the
   machine did not stop at an error. This turns "To Run" into a **tested** fact, and the result
   (`works` / `partial` / `broken`, plus a screenshot hash) is stored in `status`. This is the
   equivalent of the Atom CSV's `Status` column, but measured.
5. **By hand**: any entry can be overridden in the JSON, and a hand value is never overwritten.

The recorded `start.run` is a list of lines to type, exactly as in the Atom's `To Run` column, so the menu
program's launch routine is the same idea: type the lines into the keyboard buffer (or `OSCLI` them).

### 2.5 The menu program on the Electron

Constraint: the Atom's menu is hand-written 6502 assembled with beebasm, with binary data tables. We
should do the same shape but need not copy the machinery. Options:

| Option | Pro | Con |
|---|---|---|
| **A. BBC BASIC menu** reading a data file | Trivial to change, small, runs on any Electron with BASIC, easy to test in the emulator | Slow to sort big lists; 32K RAM is tight with thousands of titles |
| **B. 6502 menu with Atom-style tables** | Fast, small, scales to the whole library, can reuse the Atom's table format idea | An assembler is needed (write a tiny one in Rust, or use `beebasm`, which we should not require) |

Recommendation: **build A first** (menu in BASIC, data in the Atom's *shape*: title records with a
publisher id, genre id and a run index, plus string tables and sorted pointer tables, written by the Rust
tool), because it proves the whole chain; keep the table layout compatible with `MenuDataFormat.txt` so
that a 6502 menu (B) can replace the BASIC one later without changing the data. Menu behaviour:
choose by section (chunk), publisher, genre or title; show title, publisher, year, status; Return starts it
(the launch lines come from the record); Escape goes back.

### 2.6 Output formats ("SD card format")

* **`.ssd` images**: DFS discs, up to 31 files and about 200K per side. A big library cannot fit on one,
  so the tool fills a series of discs (split by section or publisher), plus a boot disc holding the
  menu. `DiskImage::add_file` and `to_bytes` exist already; `!BOOT` with option 3 starts the menu.
* **SD card**: I need to know which interface you mean. For the Electron the practical ones are MMFS /
  GoMMC (a card holding many `.ssd` images, usually as a single `BEEB.MMB` container or a folder of
  `.ssd` files). The plan is to write a **folder of `.ssd` files plus an optional MMB container**, and
  add emulation of the card later if you want to run it in electron-rs (the Atom needed an AtoMMC
  emulation for the same reason). Question 3 below.
* Tape-only titles: kept as `.uef` files beside the discs, listed in the menu with a "tape" mark (a menu
  on disc cannot start a tape by itself except by typing `*TAPE` then `CHAIN ""` for the user), and
  played by the emulator's tape deck.

### 2.7 Emulator integration

* `electron-rs --disk menu1.ssd --run '*MENU'`-style start (`--run` auto-typing is on the "not done"
  list in plan.md; it is needed here, and tiny).
* The tool's `analyse` step uses the emulator as a library (the same `Electron` type, headless).

## 3. Milestones

| # | Milestone | Done when |
|---|---|---|
| **N0** | Settle the open questions (section 5); add `--run` | Answers recorded here |
| **N1** | Database and local-folder source: scan a folder of `.ssd`/`.uef`, write `electron.json`, preference rule, cache | A folder of discs produces a catalogue; re-running changes nothing; tests on fixtures |
| **N2** | Start-up analysis (2.4 steps 1 to 3 and 5) | Each of ten known discs/tapes gets the right `run` lines; unit tests per rule |
| **N3** | Test-by-running (2.4 step 4) | Titles are marked works/broken from a headless run; golden screenshot hashes |
| **N4** | Menu data and the BASIC menu; build `.ssd` series | The menu boots in the emulator, lists, sorts, and launches a title from a second disc (via a disc swap: see questions) |
| **N5** | Stairway to Hell source (listing and fetch, cached, slow) | `scan --source sth Acornsoft` fills the catalogue from the real listing; fetch obeys limits |
| **N6** | AEW metadata (publisher pages) | Genre, author and year filled in from the saved publisher pages; the parser is tested on recorded pages and survives layout changes with a clear error |
| **N7** | SD-card layout (MMB and folder) and, if wanted, the card in the emulator | Card image builds; emulator can read it |
| **N8** | 6502 menu (Atom-table compatible) | Replaces the BASIC menu |

Same style as before: commit per milestone, decisions logged in this file.

## 4. Risks

* **Copyright and terms.** The files are commercial software of the 1980s and the sites' terms differ.
  The tool only downloads from sources that publish downloads, never bulk-fetches a site that sells them,
  keeps what it fetches in a local cache (not in git), and ships no software. The repository will
  contain the catalogue (facts: titles, publishers, how to start them), not the files.
* **Disc size.** DFS discs are small (about 200K); a menu over many titles needs several discs, and a
  running menu cannot swap discs on its own. Mitigation: ADFS images (larger), the SD card, or one
  disc per section with a boot disc that tells you which to insert.
* **Starting a program is unreliable** for protected or multi-part software; hence the tested `status`
  and hand overrides.
* **Site changes.** The AEW pages are database driven and stable since 2019, but a parser must fail
  loudly, not guess.

## 5. Questions for you

1. **Sources.** The site gives us the catalogue but not the files (section 1). Do you want the local
   folder and Stairway to Hell as the file sources, with AEW as metadata? Do you have your own copies
   (for example the DVD) we should design the local-folder source around?
2. **Scope for the first run.** Proposed test case: Acornsoft, about 60 titles, because it has the
   cleanest data and many tapes. Agreed?
3. **"SD card format".** MMFS/GoMMC (`.ssd` files or `BEEB.MMB`), or something else? And should the
   emulator learn to read one?
4. **Menu in BASIC first** (2.5, option A), 6502 later? Or straight to the Atom-style 6502 menu?
5. **Where it lives.** A second binary in this crate (simplest), or a separate repository `electron-menu`
   that depends on this one as a library (cleaner, and the shared `acorn-common` crate idea from plan.md
   would then also serve it)?
6. **Preference order** in 2.3: DFS, then ADFS, then tape. Right?

## 6. Progress log

(empty: nothing has been built yet)
