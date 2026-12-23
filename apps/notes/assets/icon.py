"""Draws the app icon: a pine green tile with a sheet of paper.

Run from the repository root: python3 -I apps/notes/assets/icon.py
"""

import struct
import zlib
from pathlib import Path

SIZE = 1024
TILE = (17, 96, 71)
PAPER = (247, 250, 248)
INK = (17, 96, 71)
FOLD = (183, 214, 201)


def rounded(x, y, left, top, right, bottom, radius):
    """Coverage of a pixel by a rounded rectangle."""
    cx, cy = (left + right) / 2, (top + bottom) / 2
    dx = abs(x - cx) - (right - left) / 2 + radius
    dy = abs(y - cy) - (bottom - top) / 2 + radius
    outside = (max(dx, 0) ** 2 + max(dy, 0) ** 2) ** 0.5
    distance = outside + min(max(dx, dy), 0) - radius
    return min(max(0.5 - distance, 0.0), 1.0)


def blend(under, over, alpha):
    return tuple(u + (o - u) * alpha for u, o in zip(under, over))


def pixel(x, y):
    tile = rounded(x, y, 100, 100, 924, 924, 184)
    if tile == 0:
        return (0, 0, 0, 0)
    color = TILE
    sheet = rounded(x, y, 302, 234, 722, 790, 40)
    # The corner of the sheet is folded over.
    cut = min(max((y - 234) - (x - 598) + 0.5, 0.0), 1.0)
    color = blend(color, PAPER, sheet * cut)
    flap = rounded(x, y, 598, 234, 722, 358, 24) * (1 - cut)
    color = blend(color, FOLD, flap)
    for top, right in ((436, 640), (528, 640), (620, 542)):
        color = blend(color, INK, rounded(x, y, 384, top, right, top + 40, 20))
    return (*(round(c) for c in color), round(tile * 255))


def chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))


def main():
    rows = bytearray()
    for row in range(SIZE):
        rows.append(0)
        for column in range(SIZE):
            rows.extend(pixel(column + 0.5, row + 0.5))
    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + chunk(b"IEND", b"")
    )
    Path(__file__).with_name("icon.png").write_bytes(png)


if __name__ == "__main__":
    main()
