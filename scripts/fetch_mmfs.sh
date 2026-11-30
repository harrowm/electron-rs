#!/usr/bin/env bash
# Downloads the MMFS ROM (hoglet67/MMFS, release 1.61) that the SD card uses and
# puts it in roms/. It is NOT committed: the MMFS repository has no licence
# file, so the ROM is fetched from its release instead (see plan_mmc.md).
#
#   roms/eswmmfs.rom   MMFS/E/ESWMMFS.rom: Electron, sideways RAM build (PAGE=&E00),
#                      for the Plus 1 printer-port interface
#
# Safe to run again; it checks the download against a known checksum.
set -euo pipefail
cd "$(dirname "$0")/.."

URL=https://github.com/hoglet67/MMFS/releases/download/mmfs_1_61_0/mmfs_1_61_20261023_1133.zip
ZIP_SHA=6e2cd120bee3ca9ba0c1d3bc9ae40f97ee4184147a5013cec5609f71dadecfaa
ROM_SHA=c729bb2490b4dafcc702c51c1e96c0b30cfea00b67febe63260f0e36a7b2c2f8

if [ -f roms/eswmmfs.rom ] && [ "$(shasum -a 256 roms/eswmmfs.rom | cut -d' ' -f1)" = "$ROM_SHA" ]; then
    echo "roms/eswmmfs.rom is already there."
    exit 0
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading MMFS 1.61 (13 MB)..."
curl -fsSL "$URL" -o "$tmp/mmfs.zip"
[ "$(shasum -a 256 "$tmp/mmfs.zip" | cut -d' ' -f1)" = "$ZIP_SHA" ] || { echo "checksum mismatch for the download" >&2; exit 1; }
unzip -q -o -j "$tmp/mmfs.zip" MMFS/E/ESWMMFS.rom -d "$tmp"
[ "$(shasum -a 256 "$tmp/ESWMMFS.rom" | cut -d' ' -f1)" = "$ROM_SHA" ] || { echo "checksum mismatch for the ROM" >&2; exit 1; }
cp "$tmp/ESWMMFS.rom" roms/eswmmfs.rom
echo "roms/eswmmfs.rom ready."
