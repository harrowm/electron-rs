#!/usr/bin/env python3
"""Writes a deterministic script of CPU bus accesses for the VHDL testbench.

For each of the display modes 0 to 6 it writes the mode to FE07, then a
pseudo-random mix of ROM reads, RAM reads and writes, and I/O accesses.
Modes 0 to 2 get one field's worth of accesses, mode 3 (text, with its blank
character-row lines and 250-line picture) over two whole fields, and the 40-byte
modes a short run (the display never holds the CPU there).
Usage: gen_script.py OUT
"""
import sys

out = sys.argv[1]
counts = {0: 20000, 1: 20000, 2: 20000, 3: 45000, 4: 3000, 5: 3000, 6: 3000}
state = 0x2545F491

def rnd(n):
    global state
    state = (state * 1103515245 + 12345) & 0x7FFFFFFF
    return (state >> 8) % n

lines = []
for mode in range(7):
    lines.append(f"FE07 0 {(mode << 3) | 0x02:02X}")
    for _ in range(counts[mode]):
        k = rnd(100)
        if k < 35:
            lines.append(f"{0xC000 + rnd(0x3B00):04X} 1 00")        # OS ROM read
        elif k < 65:
            lines.append(f"{rnd(0x8000):04X} 1 00")                 # RAM read
        elif k < 85:
            lines.append(f"{rnd(0x8000):04X} 0 {rnd(256):02X}")     # RAM write
        elif k < 92:
            lines.append(f"{0xFC00 + rnd(0x200):04X} 1 00")         # FRED/JIM/SHEILA read
        else:
            # ULA write that is harmless to timing: counter or palette
            reg = [0x6, 0x8, 0x9, 0xA, 0xB, 0xC, 0xD, 0xE, 0xF][rnd(9)]
            lines.append(f"FE{reg:02X} 0 {rnd(256):02X}")
open(out, "w").write("\n".join(lines) + "\n")
