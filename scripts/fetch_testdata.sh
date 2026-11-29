#!/usr/bin/env bash
# Downloads the external test data into the git-ignored testdata/:
#   testdata/hardware/   real-hardware logic analyser captures (ElectronFpga)
# Run with no arguments. Tests that need the data print SKIPPED without it, or
# fail if REQUIRE_TEST_DATA=1 (as in CI).
set -euo pipefail
cd "$(dirname "$0")/.."
dir=testdata/hardware
mkdir -p "$dir"
base=https://raw.githubusercontent.com/hoglet67/ElectronFpga/master/timings
for ula in ferranti_ula synertek_ula; do
  for f in run_mode4 run_mode6; do
    mkdir -p "$dir/$ula"
    [ -s "$dir/$ula/$f.log" ] || curl -fsSL "$base/$ula/$f.log" -o "$dir/$ula/$f.log"
  done
done
echo "test data ready in $dir"
