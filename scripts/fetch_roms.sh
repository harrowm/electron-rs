#!/usr/bin/env bash
# Re-downloads the Electron ROMs in roms/ from hoglet67/ElectronFpga and checks
# them against roms/SHA256SUMS. They are already committed; this is for
# checking them, or restoring them after an accident.
set -euo pipefail
cd "$(dirname "$0")/.."
base=https://raw.githubusercontent.com/hoglet67/ElectronFpga/master/roms
curl -fsSL "$base/os100.rom"  -o roms/os100.rom
curl -fsSL "$base/Basic2.rom" -o roms/basic2.rom
(cd roms && shasum -a 256 -c SHA256SUMS)
