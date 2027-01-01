#!/usr/bin/env python3
"""Generuje ikonę Ejectry (apps/ejectra/ejectra.ico) — czysty Python, bez zależności.

Ikona: niebieski zaokrąglony kafel, biały trójkąt „wysuń” i miętowa belka (bezpiecznie).
Ten sam plik trafia do exe, paska tytułu, paska zadań i zasobnika.
Rozmiary: 16–128 px jako BMP 32-bit, 256 px jako PNG.
Krawędzie wygładzamy z funkcji odległości (SDF), więc są ostre w każdym rozmiarze.

Użycie:
    python scripts/generate_icon.py [wynik.ico] [--png podglad.png]
"""

import math
import struct
import sys
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]

TOP = (59, 141, 255)      # jasny błękit
BOTTOM = (22, 62, 176)    # granat
WHITE = (255, 255, 255)
MINT = (94, 240, 176)
SHADOW = (8, 26, 90)


def rounded_rect(x, y, cx, cy, hw, hh, r):
    """Odległość ze znakiem od zaokrąglonego prostokąta."""
    qx = abs(x - cx) - (hw - r)
    qy = abs(y - cy) - (hh - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def triangle(x, y, points):
    """Odległość ze znakiem od trójkąta."""
    best = float("inf")
    signs = []
    for i in range(3):
        ax, ay = points[i]
        bx, by = points[(i + 1) % 3]
        ex, ey, px, py = bx - ax, by - ay, x - ax, y - ay
        t = max(0.0, min(1.0, (px * ex + py * ey) / (ex * ex + ey * ey)))
        best = min(best, math.hypot(px - ex * t, py - ey * t))
        signs.append(ex * py - ey * px >= 0)
    return -best if len(set(signs)) == 1 else best


def over(base, color, alpha):
    """Składanie `color` z kryciem `alpha` na pikselu RGBA."""
    r, g, b, a = base
    out = alpha + a * (1 - alpha)
    if out <= 0:
        return (0, 0, 0, 0.0)
    mix = lambda c, d: (c * alpha + d * a * (1 - alpha)) / out
    return (mix(color[0], r), mix(color[1], g), mix(color[2], b), out)


def pixel(x, y, px):
    """Kolor w układzie jednostkowym 0..1; `px` = rozmiar piksela w tych jednostkach."""
    cover = lambda d: max(0.0, min(1.0, 0.5 - d / px))
    color = (0, 0, 0, 0.0)

    t = max(0.0, min(1.0, (y - 0.04) / 0.92))
    tile = tuple(TOP[i] + (BOTTOM[i] - TOP[i]) * t for i in range(3))
    body = rounded_rect(x, y, 0.5, 0.5, 0.47, 0.47, 0.22)
    color = over(color, tile, cover(body))

    # Małe rozmiary: większy znak, bez cienia (inaczej się zlewa).
    small = px > 1 / 28
    grow = 1.07 if small else 1.0
    sx, sy = 0.5 + (x - 0.5) / grow, 0.5 + (y - 0.5) / grow
    corner = 0.025
    arrow = [(0.5, 0.225), (0.775, 0.555), (0.225, 0.555)]

    def mark(ux, uy):
        return (
            (triangle(ux, uy, arrow) - corner) * grow,
            rounded_rect(ux, uy, 0.5, 0.715, 0.30, 0.062, 0.05) * grow,
        )

    if not small:
        d_arrow, d_bar = mark(sx, sy - 0.028)
        soft = max(0.0, min(1.0, 0.5 - min(d_arrow, d_bar) / 0.04))
        color = over(color, SHADOW, 0.35 * soft * cover(body))

    d_arrow, d_bar = mark(sx, sy)
    color = over(color, WHITE, cover(d_arrow))
    color = over(color, MINT, cover(d_bar))
    return color


def render(size):
    """Wiersze RGBA od góry."""
    rows = []
    for j in range(size):
        row = bytearray()
        for i in range(size):
            r, g, b, a = pixel((i + 0.5) / size, (j + 0.5) / size, 1 / size)
            row += bytes((round(r), round(g), round(b), round(a * 255)))
        rows.append(bytes(row))
    return rows


def png(size, rows):
    raw = b"".join(b"\x00" + row for row in rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def bmp(size, rows):
    """DIB dla ICO: nagłówek z podwojoną wysokością, BGRA od dołu, maska AND."""
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = bytearray()
    for row in reversed(rows):
        for i in range(0, len(row), 4):
            r, g, b, a = row[i : i + 4]
            pixels += bytes((b, g, r, a))
    mask_row = ((size + 31) // 32) * 4
    return header + bytes(pixels) + bytes(mask_row * size)


def ico():
    images = []
    for size in SIZES:
        rows = render(size)
        images.append((size, png(size, rows) if size == 256 else bmp(size, rows)))
    offset = 6 + 16 * len(images)
    directory = struct.pack("<HHH", 0, 1, len(images))
    for size, data in images:
        side = 0 if size == 256 else size
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return directory + b"".join(data for _, data in images)


def main():
    args = sys.argv[1:]
    preview = None
    if "--png" in args:
        i = args.index("--png")
        preview = Path(args[i + 1])
        del args[i : i + 2]
    target = Path(args[0]) if args else Path(__file__).resolve().parent.parent / "apps/ejectra/ejectra.ico"
    target.write_bytes(ico())
    print(f"Zapisano {target}")
    if preview:
        preview.write_bytes(png(256, render(256)))


if __name__ == "__main__":
    main()
