#!/usr/bin/env python3
"""Draw the Windows installer's header and sidebar bitmaps from the app icon.

NSIS wants 24-bit BMP files of fixed sizes: the header of the inner pages is 150x57, the sidebar
of the welcome and finish pages 164x314. Both are the app icon (desktop/src-tauri/icons/icon.png)
on white, scaled down by area averaging. The standard library only: no image package needed.
Run it after the icon changes and commit the two files it writes beside itself:

    python3 packaging/windows/make-installer-art.py
"""

from __future__ import annotations

import struct
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ICON = HERE.parent.parent / "desktop" / "src-tauri" / "icons" / "icon.png"
WHITE = (255, 255, 255)


def read_png(path: Path) -> tuple[int, int, list[tuple[int, int, int, int]]]:
    """Decode an 8-bit RGB or RGBA, non-interlaced PNG into RGBA pixels, row by row."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path} is not a PNG file")
    pos, idat, header = 8, b"", None
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind, body = data[pos + 4 : pos + 8], data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
    if header is None:
        raise ValueError(f"{path} has no IHDR chunk")
    width, height, depth, color, _, _, interlace = header
    channels = {2: 3, 6: 4}.get(color)
    if depth != 8 or channels is None or interlace:
        raise ValueError(f"{path}: only 8-bit RGB/RGBA, non-interlaced PNG is supported")
    raw = zlib.decompress(idat)
    stride = width * channels
    rows: list[bytearray] = []
    prev = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind, line = raw[start], bytearray(raw[start + 1 : start + 1 + stride])
        unfilter(kind, line, prev, channels)
        rows.append(line)
        prev = line
    pixels = []
    for line in rows:
        for x in range(width):
            px = line[x * channels : (x + 1) * channels]
            pixels.append((px[0], px[1], px[2], px[3] if channels == 4 else 255))
    return width, height, pixels


def unfilter(kind: int, line: bytearray, prev: bytearray, bpp: int) -> None:
    """Undo one PNG scanline filter in place."""
    for i in range(len(line)):
        left = line[i - bpp] if i >= bpp else 0
        up = prev[i]
        corner = prev[i - bpp] if i >= bpp else 0
        if kind == 1:
            line[i] = (line[i] + left) & 0xFF
        elif kind == 2:
            line[i] = (line[i] + up) & 0xFF
        elif kind == 3:
            line[i] = (line[i] + (left + up) // 2) & 0xFF
        elif kind == 4:
            p = left + up - corner
            pa, pb, pc = abs(p - left), abs(p - up), abs(p - corner)
            pred = left if pa <= pb and pa <= pc else (up if pb <= pc else corner)
            line[i] = (line[i] + pred) & 0xFF


def scaled_icon(size: int) -> list[list[tuple[int, int, int]]]:
    """The icon at size x size, each target pixel the average of its source area, on white."""
    width, height, pixels = read_png(ICON)
    sums = [[[0, 0, 0, 0, 0] for _ in range(size)] for _ in range(size)]
    for y in range(height):
        ty = y * size // height
        for x in range(width):
            r, g, b, a = pixels[y * width + x]
            cell = sums[ty][x * size // width]
            cell[0] += r * a
            cell[1] += g * a
            cell[2] += b * a
            cell[3] += a
            cell[4] += 1
    out = []
    for row in sums:
        line = []
        for r, g, b, a, n in row:
            alpha = a / (255 * n)
            colour = (r / a, g / a, b / a) if a else WHITE
            line.append(tuple(round(c * alpha + w * (1 - alpha)) for c, w in zip(colour, WHITE)))
        out.append(line)
    return out


def canvas(width: int, height: int, icon_size: int, left: int, top: int) -> list[list[tuple]]:
    """A white image of width x height with the icon's top-left corner at (left, top)."""
    image = [[WHITE] * width for _ in range(height)]
    for y, row in enumerate(scaled_icon(icon_size)):
        image[top + y][left : left + icon_size] = row
    return image


def write_bmp(path: Path, image: list[list[tuple]]) -> None:
    """Write a bottom-up 24-bit BMP, rows padded to four bytes."""
    height, width = len(image), len(image[0])
    pad = (4 - width * 3 % 4) % 4
    body = b"".join(
        b"".join(bytes((b, g, r)) for r, g, b in row) + b"\0" * pad for row in reversed(image)
    )
    info = struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(body), 2835, 2835, 0, 0)
    head = struct.pack("<2sIHHI", b"BM", 14 + len(info) + len(body), 0, 0, 14 + len(info))
    path.write_bytes(head + info + body)


def main() -> int:
    write_bmp(HERE / "header.bmp", canvas(150, 57, 45, 8, 6))
    write_bmp(HERE / "sidebar.bmp", canvas(164, 314, 112, 26, 48))
    print(f"wrote {HERE / 'header.bmp'} and {HERE / 'sidebar.bmp'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
