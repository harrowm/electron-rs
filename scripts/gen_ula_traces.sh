#!/usr/bin/env bash
# Regenerates the golden files in tests/golden/ from a VHDL simulation of the real
# ULA design: ula_clken.{script,log}.gz (when each CPU access completes) and
# ula_video.{script,log}.gz (a hash of the picture, line by line). Needs GHDL; ordinary `cargo test`
# does not (it reads the committed files).
#
#   GHDL=/path/to/ghdl [GHDL_PREFIX=/path/to/lib/ghdl] [GHDL1=/path/to/ghdl1-llvm] \
#       ./scripts/gen_ula_traces.sh
#
# The ULA design is hoglet67/ElectronFpga (GPL-3.0), downloaded into testdata/vhdl.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${GHDL:?set GHDL to the ghdl executable}"
dir=testdata/vhdl
mkdir -p "$dir"
base=https://raw.githubusercontent.com/hoglet67/ElectronFpga/master/src/common
fetch() { [ -s "$dir/$(basename "$1")" ] || curl -fsSL "$base/$1" -o "$dir/$(basename "$1")"; }
for f in ElectronULA.vhd RAM/RAM_32K_DualPort.vhd RAM/RAM_20K_DualPort.vhd MC6522/m6522.vhd \
         mode7/mc6845.vhd mode7/saa5050.vhd mode7/saa5050_rom_dual_port.vhd \
         mode7/saa5050_rom_dual_port_uninitialized.vhd mist_scandoubler.vhd; do fetch "$f"; done
cp scripts/vhdl/tb.vhd "$dir/tb.vhd"
cp scripts/vhdl/tb_video.vhd "$dir/tb_video.vhd"
# For the video test the RAM must hold a known pattern: (167 i + 91 (i/256) + 13) mod 256.
python3 -I - "$dir/RAM_32K_DualPort.vhd" "$dir/RAM_32K_DualPort_init.vhd" <<'PY'
import sys
src = open(sys.argv[1]).read()
src = src.replace("use ieee.std_logic_unsigned.all;", "use ieee.std_logic_unsigned.all;\nuse ieee.std_logic_arith.all;", 1)
src = src.replace("    shared variable RAM : ram_type;", """    impure function init_ram return ram_type is
        variable r : ram_type;
    begin
        for i in 0 to 32767 loop
            r(i) := conv_std_logic_vector((i * 167 + (i / 256) * 91 + 13) mod 256, 8);
        end loop;
        return r;
    end function;
    shared variable RAM : ram_type := init_ram;""")
open(sys.argv[2], "w").write(src)
PY
# An FPGA starts every register at 0; a simulator starts them undefined ('U'),
# and the video counters never recover. Give the design's signals initial
# values (in a copy, leaving the download untouched).
python3 -I - "$dir/ElectronULA.vhd" "$dir/ElectronULA_init.vhd" <<'PY'
import re, sys
src = open(sys.argv[1]).read()
src = re.sub(r"^(\s*signal [\w, ]+:\s*std_logic_vector\([^)]*\));", r"\1 := (others => '0');", src, flags=re.M)
src = re.sub(r"^(\s*signal [\w, ]+:\s*std_logic);", r"\1 := '0';", src, flags=re.M)
src = re.sub(r"(signal palette\s*: palette_type);", r"\1 := (others => (others => '0'));", src)
open(sys.argv[2], "w").write(src)
PY
python3 -I scripts/vhdl/gen_script.py tests/golden/ula_clken.script
python3 -I scripts/vhdl/gen_video_script.py tests/golden/ula_video.script
opts=(--std=08 -frelaxed --ieee=synopsys)
[ -n "${GHDL1:-}" ] && opts=("--GHDL1=$GHDL1" "${opts[@]}")
( cd "$dir" &&
  for f in RAM_32K_DualPort RAM_20K_DualPort m6522 mc6845 saa5050_rom_dual_port \
           saa5050_rom_dual_port_uninitialized saa5050 mist_scandoubler ElectronULA_init tb; do
    "$GHDL" -a "${opts[@]}" "$f.vhd"
  done
  "$GHDL" -e "${opts[@]}" tb
  "$GHDL" -r "${opts[@]}" tb -gscript_name=../../tests/golden/ula_clken.script \
      -glog_name=../../tests/golden/ula_clken.log --max-stack-alloc=0 --ieee-asserts=disable
  # The video run uses the RAM with the known pattern (a separate work library).
  mkdir -p video && cd video
  for f in RAM_20K_DualPort m6522 mc6845 saa5050_rom_dual_port \
           saa5050_rom_dual_port_uninitialized saa5050 mist_scandoubler; do
    "$GHDL" -a "${opts[@]}" "../$f.vhd"
  done
  "$GHDL" -a "${opts[@]}" ../RAM_32K_DualPort_init.vhd ../ElectronULA_init.vhd ../tb_video.vhd
  "$GHDL" -e "${opts[@]}" tbv
  "$GHDL" -r "${opts[@]}" tbv -gscript_name=../../../tests/golden/ula_video.script \
      -glog_name=../../../tests/golden/ula_video.log --max-stack-alloc=0 --ieee-asserts=disable )
wc -l tests/golden/ula_*.script tests/golden/ula_*.log
# Committed compressed (the tests decompress them).
gzip -9 -n -f tests/golden/ula_clken.script tests/golden/ula_clken.log \
    tests/golden/ula_video.script tests/golden/ula_video.log
ls -l tests/golden
