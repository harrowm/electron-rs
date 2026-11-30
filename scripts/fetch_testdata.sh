#!/usr/bin/env bash
# Downloads the external test data into the git-ignored testdata/:
#   testdata/hardware/   real-hardware logic analyser captures (ElectronFpga)
#   testdata/discs/     Acorn's Welcome disc image (from Elkulator's release)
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
# Acorn's "Welcome" disc (an ADFS image), from the Elkulator v1.0 Windows release.
mkdir -p testdata/discs
if [ ! -s testdata/discs/WelcomeDisc.adf ]; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL https://elkulator.acornelectron.co.uk/ElkulatorV1.0Win.zip -o "$tmp/elk.zip"
  unzip -q -o "$tmp/elk.zip" 'discs/*' -d "$tmp"
  cp "$tmp/discs/WelcomeDisc.adf" testdata/discs/WelcomeDisc.adf
fi
echo "test data ready in $dir and testdata/discs"

# The MMFS ROM the SD card tests need (not committed; see scripts/fetch_mmfs.sh).
"$(dirname "$0")/fetch_mmfs.sh"
