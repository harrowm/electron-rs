#!/usr/bin/env bash
# Re-downloads the ROMs in roms/ and checks them against roms/SHA256SUMS. They
# are already committed; this is for checking them, or restoring them after an
# accident.
#
#   os100.rom, basic2.rom   hoglet67/ElectronFpga (roms/os100.rom, roms/Basic2.rom)
#   plus1.rom, adfs.rom, dfs.rom   the Elkulator v1.0 Windows release (roms/)
#
# (The OS and BASIC in the Elkulator release are byte for byte the same.)
set -euo pipefail
cd "$(dirname "$0")/.."
base=https://raw.githubusercontent.com/hoglet67/ElectronFpga/master/roms
curl -fsSL "$base/os100.rom"  -o roms/os100.rom
curl -fsSL "$base/Basic2.rom" -o roms/basic2.rom
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL https://elkulator.acornelectron.co.uk/ElkulatorV1.0Win.zip -o "$tmp/elk.zip"
unzip -q -o "$tmp/elk.zip" 'roms/*' -d "$tmp"
cp "$tmp/roms/plus1.rom" roms/plus1.rom
cp "$tmp/roms/adfs.rom" roms/adfs.rom
cp "$tmp/roms/dfs.rom" roms/dfs.rom
(cd roms && shasum -a 256 -c SHA256SUMS)
