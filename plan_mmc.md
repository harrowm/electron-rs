# plan_mmc.md: an SD card for the Electron (MMFS), no floppies

Goal: electron-rs gets an **emulated SD card driven by the real MMFS ROM**, as atom-rs has AtoMMC, so that
the menu builder's output can be started with no disc drive at all: `electron-rs --archive` (or
`--card FILE`) downloads or opens the collection, the machine starts, a typist types the start command, and
the menu runs. No Plus 3, no floppy images in the flow.

Status: **plan only; nothing built.** Written after reading hoglet67/MMFS (source, wiki, the 1.61 release).
Everything below marked *check* is something I read but have not yet tested.

## 1. What MMFS is, and what it needs from the machine

[MMFS](https://github.com/hoglet67/MMFS) (Martin Mather, 2012; maintained by hoglet67) is a filing-system
ROM that makes a modern SD card look like DFS discs. The card talks **SPI**; the ROM bit-bangs or drives
some interface to it. The release zip has a ready-built 16K ROM for every machine and every interface
(`MMFS/<interface>/<rom>.rom`), so **we do not assemble anything**: we fetch the release.

Two versions with different card contents:

| | Card holds | Finding the discs |
|---|---|---|
| **MMFS** (v1) | one big file, `BEEB.MMB`, with up to 511 disc images and a catalogue | `*DIN n` mounts disc n of the MMB in a drive |
| **MMFS2** | `.ssd`/`.dsd` files as ordinary FAT32 files | `*DIN name` mounts a file |

**v1 can also use a raw card with no FAT at all.** Its `FATLoadRootDirectory` reads sector 0, checks for the
FAT boot-sector signature, and if it is not a FAT volume says *"Assume sector 0 is start of image"*. So
the emulated card can be **a raw MMB file**: sector 0 of the card is the MMB's catalogue. No FAT32 anywhere,
which is what was asked for.

**The MMB format** (wiki `MMB-File-Format`, from MMB_Utils): a catalogue of 512 sixteen-byte entries
(8,192 bytes; entry 0 is the header with the `*ONBOOT` disc numbers, entries 1 to 511 are disc names and a
status byte: `&00` locked, `&0F` read/write, `&F0` unformatted), then the discs, each an 800-sector
(204,800-byte) single-sided DFS image. Disc n starts at `8192 + n x 204800`. A standard MMB is 104,665,088
bytes. That is exactly what `DiskImage::to_bytes` already produces for each disc.

### 1.1 Interfaces on the Electron (all in the release)

| Folder | Hardware | Registers | Verdict for emulation |
|---|---|---|---|
| **`E`** | **Plus 1 printer port**, MMC wired to it ([stardot thread](https://www.stardot.org.uk/forums/viewtopic.php?f=3&t=12737)) | write `&FC71`: D0 = MOSI, D1 = SCK; read `&FC72` bit 7 = MISO ("Ack") | **First choice.** We already model the Plus 1 and `&FC71`/`&FC72`; our `&FC72` bit 7 is documented as "printer busy (never)", free to be MISO. Bit-banged, so no timing constraints. |
| `S` | ElkSD / MasterSD (Ramtop Retro) | `&FC80` SPI data (write starts an 8-bit transfer, read gets the reply), `&FC81` status (bit 0 busy; write = clock speed) | Second choice: a byte-wide SPI controller, simplest and fastest, but needs `&FC80-1` and a "busy" model. |
| `U`, `T` | 6522 VIA user port at `&FCB0` (turbo uses the shift register) | a whole 6522 | More work (a VIA), no benefit. |
| `G` | Mega Games Cartridge (in development) | | No. |
| `M` | Memory-mapped SPI at `&FE1C` | for b-em/BeebEm, not the Electron's map | No. |

ROM files per interface: `EMMFS.rom` (PAGE = `&1900`, fits in an ordinary ROM slot) and `ESWMMFS.rom`
(sideways-RAM build, **PAGE = `&E00`**, uses its own slot as workspace).

**PAGE = `&E00` matters.** The tape-to-disc conversion in `plan_menu.md` fails or is doubtful for many
Acornsoft titles because they load below `&1D00`, where the Plus 3's DFS keeps its workspace. With
`ESWMMFS` PAGE stays `&E00` as it is on a tape machine. So the SWRAM build is the better target, and we
already have the mechanism it needs (`Memory::set_workspace_ram`: a slot that is RAM, added for the
DFS ROM), and `MAGIC_ADDRESS = &B5FE` in its source says the ROM/RAM split it expects. *check*

### 1.2 What the card must answer

From `MMC.asm` the ROM uses: `CMD0` (go idle), `CMD1` and `CMD8`/`CMD55`+`ACMD41`/`CMD58` (the init
sequence for MMC, SD v1, SD v2/SDHC), `CMD16` (block length), the CID/CSD reads, `CMD17` (read block),
`CMD24` (write block) and the multi-block forms where the ROM uses them. *check by tracing the real ROM
against the model; the model should log any command it does not know.*

### 1.3 Licence

I found **no `LICENSE` file** in the MMFS repository (the API reports none). So: **do not commit the ROMs**.
A script (like `scripts/fetch_roms.sh`) downloads the release zip and unpacks the two ROMs into `roms/`,
and the emulator tells you to run it if they are missing. Ask the maintainer (or check the Stardot thread)
before ever committing them.

## 2. Design

```
host: card.mmb (raw MMB)  or  a folder of .ssd (the "card" is built in memory)
   |
   v   machine/mmb.rs      the MMB container: catalogue, disc slots, sector (disc, n) <-> byte offset
   v   machine/sdcard.rs   an SD card in SPI mode: command framing, R1/R3/R7 replies, data tokens, CRC
   v   machine/spi.rs      a Plus 1 printer port that is also an SPI bus (E interface); later &FC80 (S)
   v   machine/expansion   the Plus 1 hands &FC71/&FC72 to the SPI bus when a card is fitted
 6502: ESWMMFS.rom in a sideways RAM slot (or EMMFS.rom in ROM), *DIN, *DCAT, LOAD, SAVE ...
```

* **`mmb.rs`**: `Mmb` over a `Vec<u8>` (or a file): `create(discs)`, `disc(n) -> DiskImage`,
  `set_disc`, `names`, and `from_folder`/`from_ssds` to build one from loose `.ssd` files (the menu
  builder's output). Pure data, heavily unit-tested against the documented layout.
* **`sdcard.rs`**: the card is a state machine fed one MOSI byte at a time, returning one MISO byte: idle
  (waiting for a command), receiving a 6-byte command, answering (R1, R3, R7), sending a data block
  (`&FE` token, 512 bytes, 2 CRC bytes) and receiving one (`&FE` token, data, CRC, data-response token,
  busy). Capacity and a card type (SD v2) it reports in CSD. Sector n of the card = bytes `512 n..` of the
  backing store. Writes go to the backing store; for a file it is written back on a clean exit and on
  request; for an in-memory card from a folder they are discarded unless `--card-save FILE` is given.
* **`spi.rs`** (E interface): two bits in, one bit out. A write to `&FC71` with SCK rising samples MOSI;
  when 8 bits have arrived a byte goes to the card, and its reply is shifted out one bit per SCK fall;
  a read of `&FC72` returns the current MISO in bit 7. The Plus 1's other `&FC72` bits are unchanged.
  This is cheap: the ROM clocks 8 bits per byte with two stores each.
* **Chip select**: MMFS (E build) has no separate select line; the card is always selected.
  *check in `MMC_PrinterCommon.asm`.*
* **Card insertion**: `--card FILE` (a raw `.mmb`), `--card-folder DIR` (loose `.ssd`, an MMB made in
  memory), File > Card. A card fits the Plus 1 (the E interface lives behind it); MMFS goes in a ROM slot
  below the others that matter (it has to win `*DISC`, or be selected by `*MMFS`).
* **Machine start**: with a card the ROM is `ESWMMFS.rom` loaded into a **RAM** slot; the machine is a
  tape-style Electron (PAGE `&E00`) whose default filing system is the card.

## 3. How the menu uses it

The menu program from `plan_menu.md` becomes **disc 0 of the MMB** (its `!BOOT` is `*EXEC`ed, or the
card's `*ONBOOT` / `*DIN 0` boot option runs it). Every title is its own disc in the MMB; the menu does
`*DIN n` to mount a title (no "put disc N in the drive" step), then `CHAIN`/`*RUN`. The catalogue
(`catalogue/*.json`) already records how each title starts; the builder gains `--mmb FILE`.

## 4. The typist and `--archive` (what was actually asked for)

Independent of the card: as in atom-rs, `--archive` downloads the collection into a cache once
(`~/.cache/electron-rs`), builds the card/discs from it if they are missing, fits everything, and a
**typist** types the start command after boot (`*MMFS` or `*DIN 0` then `*EXEC !BOOT`, or `*MENU` if the
menu is made a `*` command). `--run TEXT` in general: type this after the machine has booted.
Until the card exists this can be done with the Plus 3 discs we already build; the same code path.

## 5. Tests (independent oracles first)

1. **The real MMFS ROM is the oracle for the card.** With `EMMFS.rom`/`ESWMMFS.rom` and a model that logs
   unknown commands: the ROM initialises the card (`*MMFS` reports the card, `*DCAT` lists the MMB's
   disc names), `*DIN 1` then `*CAT` shows the first disc's files, `LOAD`/`CHAIN` of a file from an MMB
   disc runs it, `SAVE` writes a file and survives a re-open of the card. Failing tests tell us which
   command or register we got wrong.
2. **The container**: build an MMB with the documented layout and read it with an independent reader
   (hand-computed offsets for disc 0, 1 and 510; the example in the wiki, `*ONBOOT 3 500` = `&F4`, `&01`).
3. **The card model**: frame-level unit tests (CMD0 answers `&01`; CMD8 echo; a read of block n returns
   exactly bytes `512 n..`; a write is acknowledged with `&05`; an unknown command answers `&04`).
4. **The Plus 1 shim**: bit-by-bit SPI sequences into `&FC71`/`&FC72`, including that existing joystick and
   printer behaviour is unchanged.
5. **Menu end to end**: build an MMB from the Acornsoft discs, boot, `*EXEC` the menu, start a title by
   `*DIN`, assert its screen. Fails without the ROMs, skipped with a message otherwise (as the other
   real-ROM tests are).
6. Coverage floors for the new modules, as for the rest.

## 6. Milestones

| # | Milestone | Done when |
|---|---|---|
| **C0** | Fetch script for the MMFS ROMs; read `MMC_PrinterCommon.asm`/`MMC.asm` to fix the exact SPI behaviour and command list | notes added here |
| **C1** | `mmb.rs`: the container, from loose SSDs and to/from a file | layout tests pass |
| **C2** | `sdcard.rs`: the SPI-mode card over an MMB | frame tests pass |
| **C3** | `spi.rs` + Plus 1 wiring + ROM slot + `--card`; **real EMMFS boots and lists the MMB** | `*DCAT` shows the disc names |
| **C4** | `ESWMMFS` in a RAM slot (PAGE `&E00`); `*DIN`, `LOAD`, `SAVE` | save/load round trip on the card |
| **C5** | `electron-menu build --mmb`; the menu as disc 0; start by `*DIN` | menu starts a title from the card, headless |
| **C6** | `--archive`, the typist (`--run`), settings and UI (card in the Hardware menu) | `electron-rs --archive` ends in the menu with no typing |
| C7 | The `S` interface (`&FC80/81`) as an alternative, only if wanted | |

## 7. Open questions

1. **Interface**: the Plus 1 printer port (`E`) first? It is the one that needs no new registers. (I would
   not start with the VIA user port.)
2. **ROM licence**: the plan fetches the ROMs by script rather than committing them. Agreed?
3. **PAGE**: target `ESWMMFS` (PAGE `&E00`, better for tape-era software) over `EMMFS` (`&1900`)?
4. **Writes**: keep writes to a raw `.mmb` in place, or never touch the user's file and keep changes in a
   sidecar? (Saving games to the card is the point of a card, so in place is my suggestion, with a backup
   copy made the first time.)
