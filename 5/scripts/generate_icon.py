#!/usr/bin/env python3
"""Generuje ikony Ejectry — czysty Python, bez zależności.

  apps/ejectra/ejectra.ico        ikona programu: sam pendrive
  apps/ejectra/icons/pendrive.ico pamięć USB na karcie i w menu
  apps/ejectra/icons/disk.ico     zewnętrzny dysk HDD/SSD
  apps/ejectra/icons/card.ico     czytnik kart

Rozmiary 16–128 px jako BMP 32-bit, 256 px jako PNG. Krawędzie wygładzamy z funkcji
odległości (SDF), więc są ostre w każdym rozmiarze.

Użycie:
    python scripts/generate_icon.py [--png katalog_na_podglady]
"""

import math
import struct
import sys
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]

WHITE = (255, 255, 255)
BLUE_TOP = (52, 132, 246)
BLUE_BOTTOM = (20, 56, 168)
GREEN_TOP = (46, 204, 113)
GREEN_BOTTOM = (17, 140, 76)
OUTLINE = (20, 30, 52)
METAL = (214, 220, 230)
METAL_DARK = (96, 106, 124)
SLATE_TOP = (88, 102, 128)
SLATE_BOTTOM = (38, 46, 66)
ORANGE_TOP = (255, 178, 46)
ORANGE_BOTTOM = (226, 112, 12)
GOLD = (255, 224, 130)


# --- figury (odległość ze znakiem, układ 0..1) ---------------------------------

def box(cx, cy, w, h, r):
    def sdf(x, y):
        qx = abs(x - cx) - (w / 2 - r)
        qy = abs(y - cy) - (h / 2 - r)
        return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r

    return sdf


def circle(cx, cy, r):
    return lambda x, y: math.hypot(x - cx, y - cy) - r


def polygon(points, r=0.0):
    def sdf(x, y):
        best, inside = float("inf"), False
        for i, (ax, ay) in enumerate(points):
            bx, by = points[(i + 1) % len(points)]
            ex, ey, px, py = bx - ax, by - ay, x - ax, y - ay
            t = max(0.0, min(1.0, (px * ex + py * ey) / (ex * ex + ey * ey)))
            best = min(best, math.hypot(px - ex * t, py - ey * t))
            if (ay > y) != (by > y) and x < ax + (y - ay) / (by - ay) * ex:
                inside = not inside
        return (-best if inside else best) - r

    return sdf


def grow(shape, by):
    return lambda x, y: shape(x, y) - by


def gradient(top, bottom, y0=0.0, y1=1.0):
    def color(y):
        t = max(0.0, min(1.0, (y - y0) / (y1 - y0)))
        return tuple(top[i] + (bottom[i] - top[i]) * t for i in range(3))

    return color


# --- ikony: lista warstw (figura, kolor lub gradient) --------------------------

def eject_mark(cx, cy, s):
    """Symbol „wysuń”: trójkąt i belka, `s` = szerokość."""
    return [
        (polygon([(cx, cy - 0.46 * s), (cx + 0.5 * s, cy + 0.1 * s), (cx - 0.5 * s, cy + 0.1 * s)], 0.012), WHITE),
        (box(cx, cy + 0.36 * s, s * 1.02, s * 0.2, 0.012), WHITE),
    ]


def rotated(shape, angle, cx=0.5, cy=0.5):
    """Obraca figurę wokół środka (odległości zostają poprawne)."""
    c, s = math.cos(angle), math.sin(angle)

    def sdf(x, y):
        dx, dy = x - cx, y - cy
        return shape(cx + c * dx + s * dy, cy - s * dx + c * dy)

    return sdf


def app_layers(size):
    """Sam pendrive, ukośnie, bez tła i odznak. Ciemny obrys i jasny brzeg sprawiają,
    że widać go i na jasnym, i na ciemnym pasku zadań."""
    small = size <= 24
    width = 0.46 if small else 0.42
    plug = box(0.5, 0.17, width * 0.68, 0.30, 0.03)
    body = box(0.5, 0.66, width, 0.74, 0.13)
    edge = 0.045 if small else 0.028
    turn = math.radians(45)
    # Kolor zależy tylko od `y`, więc gradient biegnie po obróconej bryle z góry na dół.
    layers = [
        (rotated(grow(plug, edge), turn), OUTLINE),
        (rotated(grow(body, edge), turn), OUTLINE),
        (rotated(plug, turn), METAL),
        (rotated(body, turn), gradient(BLUE_TOP, BLUE_BOTTOM, 0.25, 0.9)),
    ]
    if not small:
        layers += [
            (rotated(box(0.445, 0.14, 0.06, 0.08, 0.006), turn), METAL_DARK),
            (rotated(box(0.555, 0.14, 0.06, 0.08, 0.006), turn), METAL_DARK),
            (rotated(box(0.405, 0.66, 0.045, 0.50, 0.022), turn), (120, 178, 255)),
            (rotated(circle(0.5, 0.92, 0.038), turn), WHITE),
        ]
    return layers


def outlined(shape, fill, width=0.04):
    return [(grow(shape, width), OUTLINE), (shape, fill)]


def pendrive_layers(size):
    layers = []
    layers += outlined(box(0.5, 0.2, 0.34, 0.28, 0.025), METAL)
    layers += outlined(box(0.5, 0.635, 0.52, 0.62, 0.11), gradient(BLUE_TOP, BLUE_BOTTOM, 0.33, 0.95))
    layers += [
        (box(0.435, 0.18, 0.065, 0.085, 0.008), METAL_DARK),
        (box(0.565, 0.18, 0.065, 0.085, 0.008), METAL_DARK),
    ]
    layers += eject_mark(0.5, 0.64, 0.27)
    return layers


def disk_layers(size):
    case = box(0.5, 0.5, 0.74, 0.91, 0.11)
    layers = outlined(case, gradient(SLATE_TOP, SLATE_BOTTOM, 0.05, 0.95), 0.035)
    # Talerz dysku z osią i ramieniem — od razu widać, że to dysk.
    layers += [
        (circle(0.5, 0.41, 0.27), METAL),
        (circle(0.5, 0.41, 0.085), METAL_DARK),
        (circle(0.5, 0.41, 0.035), WHITE),
        (polygon([(0.70, 0.66), (0.54, 0.47), (0.59, 0.44), (0.76, 0.62)], 0.008), OUTLINE),
        (circle(0.72, 0.645, 0.05), OUTLINE),
        (box(0.44, 0.815, 0.36, 0.075, 0.03), (150, 164, 190)),
        (circle(0.74, 0.815, 0.055), GREEN_TOP),
    ]
    return layers


def card_layers(size):
    body = polygon(
        [(0.2, 0.06), (0.66, 0.06), (0.82, 0.22), (0.82, 0.94), (0.2, 0.94)], 0.025
    )
    layers = outlined(body, gradient(ORANGE_TOP, ORANGE_BOTTOM, 0.06, 0.94))
    for i in range(4):
        layers.append((box(0.29 + i * 0.125, 0.21, 0.07, 0.19, 0.012), GOLD))
    layers += eject_mark(0.51, 0.65, 0.36)
    return layers


# --- zapis ---------------------------------------------------------------------

def render(layers_of, size):
    """Wiersze RGBA od góry."""
    layers = layers_of(size)
    px = 1 / size
    rows = []
    for j in range(size):
        row = bytearray()
        for i in range(size):
            x, y = (i + 0.5) * px, (j + 0.5) * px
            r = g = b = a = 0.0
            for shape, paint in layers:
                alpha = max(0.0, min(1.0, 0.5 - shape(x, y) / px))
                if alpha <= 0:
                    continue
                color = paint(y) if callable(paint) else paint
                out = alpha + a * (1 - alpha)
                r, g, b = (
                    (c * alpha + d * a * (1 - alpha)) / out
                    for c, d in zip(color, (r, g, b))
                )
                a = out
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
    """Obraz ICO w formacie BMP: nagłówek, piksele BGRA od dołu, pusta maska AND."""
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = bytearray()
    for row in reversed(rows):
        for i in range(0, len(row), 4):
            r, g, b, a = row[i : i + 4]
            pixels += bytes((b, g, r, a))
    mask = bytes(((size + 31) // 32) * 4 * size)
    return header + bytes(pixels) + mask


def ico(layers_of):
    images = []
    for size in SIZES:
        rows = render(layers_of, size)
        images.append(png(size, rows) if size >= 256 else bmp(size, rows))
    data = struct.pack("<HHH", 0, 1, len(SIZES))
    offset = 6 + 16 * len(SIZES)
    for size, image in zip(SIZES, images):
        byte = 0 if size >= 256 else size
        data += struct.pack("<BBBBHHII", byte, byte, 0, 0, 1, 32, len(image), offset)
        offset += len(image)
    return data + b"".join(images)


def main():
    app = Path(__file__).resolve().parent.parent / "apps" / "ejectra"
    icons = {
        "ejectra": (app / "ejectra.ico", app_layers),
        "pendrive": (app / "icons" / "pendrive.ico", pendrive_layers),
        "disk": (app / "icons" / "disk.ico", disk_layers),
        "card": (app / "icons" / "card.ico", card_layers),
    }
    preview = None
    if "--png" in sys.argv:
        preview = Path(sys.argv[sys.argv.index("--png") + 1])
        preview.mkdir(parents=True, exist_ok=True)
    for name, (target, layers_of) in icons.items():
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(ico(layers_of))
        print(f"Zapisano {target}")
        if preview:
            for size in (16, 32, 40, 256):
                (preview / f"{name}-{size}.png").write_bytes(png(size, render(layers_of, size)))


if __name__ == "__main__":
    main()
