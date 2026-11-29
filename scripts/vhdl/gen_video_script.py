#!/usr/bin/env python3
"""Writes the script for the video testbench: a list of screen set-ups.

Each set-up writes the display mode (FE07), eight palette registers
(FE08-FE0F, pseudo-random), and the screen start address (FE02, FE03), then
idles for 100,000 ticks (2.5 fields) while the ULA draws. They cover the seven
modes at their usual start addresses, mode 7 (which is mode 4), and the odd
start addresses: 0 (means the default), below 0800, and ones that run off the
end of memory and wrap.
Usage: gen_video_script.py OUT
"""
import sys

state = 0x1F3A5C7
def rnd(n):
    global state
    state = (state * 1103515245 + 12345) & 0x7FFFFFFF
    return (state >> 8) % n

# (mode bits for FE07 bits 5-3, screen start address)
configs = [
    (0, 0x3000), (1, 0x3000), (2, 0x3000), (3, 0x4000),
    (4, 0x5800), (5, 0x5800), (6, 0x6000), (7, 0x5800),
    (4, 0x0000), (4, 0x0400), (4, 0x7E00), (0, 0x7400),
    (3, 0x7000), (5, 0x3140), (2, 0x7F80), (6, 0x6A40),
]
# The palette lookup of ElectronULA.vhd: for each 4-bit pixel value, the
# (register, bit) feeding red, green and blue. Registers hold the inverse of
# what is written. Used only to insist on a palette with some contrast: a
# random one can show every colour the same, which would make a set-up
# check nothing.
MAP = [
    [(1, 0), (1, 4), (0, 4)], [(7, 0), (7, 4), (6, 4)], [(1, 1), (1, 5), (0, 5)], [(7, 1), (7, 5), (6, 5)],
    [(3, 0), (3, 4), (2, 4)], [(5, 0), (5, 4), (4, 4)], [(3, 1), (3, 5), (2, 5)], [(5, 1), (5, 5), (4, 5)],
    [(1, 2), (0, 2), (0, 6)], [(7, 2), (6, 2), (6, 6)], [(1, 3), (0, 3), (0, 7)], [(7, 3), (6, 3), (6, 7)],
    [(3, 2), (2, 2), (2, 6)], [(5, 2), (4, 2), (4, 6)], [(3, 3), (2, 3), (2, 7)], [(5, 3), (4, 3), (4, 7)],
]
def colour(pixel, palette):
    r, g, b = [((~palette[reg] & 0xFF) >> bit) & 1 for reg, bit in MAP[pixel]]
    return r | g << 1 | b << 2

def contrasting_palette():
    while True:
        palette = [rnd(256) for _ in range(8)]
        shown = {colour(p, palette) for p in (0, 2, 8, 10)}
        if colour(0, palette) != colour(8, palette) and len(shown) >= 3:
            return palette

lines = []
for mode, base in configs:
    lines.append(f"FE07 0 {(mode << 3) | 0x02:02X}")
    for reg, value in enumerate(contrasting_palette()):
        lines.append(f"FE{8 + reg:02X} 0 {value:02X}")
    lines.append(f"FE02 0 {((base >> 6) & 7) << 5:02X}")
    lines.append(f"FE03 0 {(base >> 9) & 0x3F:02X}")
    lines.append("W 100000")
open(sys.argv[1], "w").write("\n".join(lines) + "\n")
