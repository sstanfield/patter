# Draws patter's icon: a dark rounded square with a light prompt ("❯" and
# a cursor block), as a PNG of SIZE pixels, written to the path given.
#   python3 make-icon.py 1024 icon_512x512@2x.png
# No dependencies: the PNG is written by hand (zlib).
import struct, sys, zlib

size, out = int(sys.argv[1]), sys.argv[2]
s = size / 1024.0
bg, fg, accent = (0x1d, 0x22, 0x2b), (0xe8, 0xec, 0xf1), (0x6c, 0xc6, 0x8c)

def inside_round_rect(x, y, x0, y0, x1, y1, r):
    if x < x0 or x >= x1 or y < y0 or y >= y1:
        return False
    cx = min(max(x, x0 + r), x1 - r)
    cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r

def on_chevron(x, y):
    # "❯": two thick strokes meeting at a point.
    px, py, t = 460 * s, 512 * s, 64 * s
    for (ax, ay) in ((330 * s, 365 * s), (330 * s, 659 * s)):
        dx, dy = px - ax, py - ay
        l2 = dx * dx + dy * dy
        u = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / l2))
        qx, qy = ax + u * dx, ay + u * dy
        if (x - qx) ** 2 + (y - qy) ** 2 <= (t / 2) ** 2:
            return True
    return False

rows = []
m = 88 * s  # margin, as macOS icons have
for y in range(size):
    row = bytearray([0])
    for x in range(size):
        X, Y = x + 0.5, y + 0.5
        if not inside_round_rect(X, Y, m, m, size - m, size - m, 185 * s):
            row += bytes((0, 0, 0, 0))
        elif on_chevron(X, Y):
            row += bytes(fg + (255,))
        elif 540 * s <= X < 690 * s and 600 * s <= Y < 664 * s:
            row += bytes(accent + (255,))
        else:
            row += bytes(bg + (255,))
    rows.append(bytes(row))

def chunk(kind, data):
    c = struct.pack(">I", len(data)) + kind + data
    return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(out, "wb").write(png)
