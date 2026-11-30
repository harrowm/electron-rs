## Which download?

| Your computer | Download |
|---|---|
| Windows (Intel/AMD) | `…-windows-x86_64.zip` |
| Windows on ARM | `…-windows-arm64.zip` |
| Mac with Apple silicon (M1 and later) | `…-macos-arm64.tar.gz` |
| Mac with an Intel chip | `…-macos-x86_64.tar.gz` |
| Linux (Intel/AMD) | `…-linux-x86_64.tar.gz` |
| Linux on ARM | `…-linux-arm64.tar.gz` |

Unpack it and run `electron-rs` (`electron-rs.exe` on Windows). The ROMs are in the `roms` folder beside it. `SHA256SUMS.txt` has the checksums.

## Requirements

* **Linux:** **glibc 2.35 or newer**, which means Ubuntu 22.04 or later, Debian 12 or later, Fedora 36 or later, or similar (check with `ldd --version`). Also the ALSA sound library (`libasound2`, installed on most desktops) and an X11 or Wayland desktop. Built on Ubuntu 22.04.
* **macOS:** macOS 11 or later on Apple silicon. The Intel build is marked for macOS 10.12 or later, but has only been tried on recent versions. The program is not signed, so run `xattr -cr` on the unpacked folder once, or right-click and choose Open.
* **Windows:** Windows 10 or 11. SmartScreen may warn about an unrecognised app: choose *More info*, then *Run anyway*.

Run `electron-rs --help` from a terminal for the options (`--tape`, `--disk`, `--plus3`, `--debug`). The [README](https://github.com/harrowm/electron-rs#readme) has the rest.

## What changed

**0.2.0**

* The Plus 3's DFS now reads and writes discs (`*CAT`, `*LOAD`, `*SAVE`): its ROM keeps its workspace in its own slot, which is now RAM.
* The Plus 3 can start in DFS instead of ADFS: **Hardware > Start the Plus 3 in DFS**, or `--dfs`. `*DISC` and `*ADFS` switch between them.
* The wall-clock test no longer fails on a loaded machine; save states carry the DFS workspace.
