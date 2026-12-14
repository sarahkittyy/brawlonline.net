"""Makes the input pictures of the nativeImage golden (native_image.probe.js, src/host/art.rs).

    python -I make_inputs.py <folder>

Each is a kind of file a search game's picture could be (search_game_art.ts reads whatever the
server's `look.art` points at): PNG of each colour type, JPEG of each kind, other formats Chromium
can decode in a page but nativeImage may not, and damaged files. Pillow 10.4. The output is
deterministic (fixed seed, no timestamps).
"""

import io
import os
import random
import struct
import sys
import zlib

from PIL import Image

out = sys.argv[1]
os.makedirs(out, exist_ok=True)


def gradient(width, height, mode="RGB"):
    image = Image.new("RGB", (width, height))
    pixels = image.load()
    for y in range(height):
        for x in range(width):
            pixels[x, y] = ((x * 255) // max(1, width - 1), (y * 255) // max(1, height - 1), ((x + y) * 7) % 256)
    return image.convert(mode) if mode != "RGB" else image


def save(name, image, **options):
    image.save(os.path.join(out, name), **options)


# PNG
rgba = gradient(64, 40).convert("RGBA")
alpha = Image.new("L", (64, 40))
alpha.putdata([(x * 4) % 256 for y in range(40) for x in range(64)])
rgba.putalpha(alpha)
save("rgba.png", rgba)
save("big_gradient.png", gradient(1200, 500))
save("wide.png", gradient(3000, 100))
save("line.png", gradient(2000, 1))
save("gray.png", gradient(30, 20, "L"))
palette = gradient(30, 20).convert("P", palette=Image.ADAPTIVE, colors=16)
save("palette.png", palette, transparency=0)
save("interlaced.png", gradient(30, 20), interlace=1)
save("rgba_big.png", rgba.resize((1000, 625), Image.NEAREST))

# 16 bits a channel (Pillow writes I;16 grey; an RGB one is written by hand).
raw = b"".join(b"\x00" + b"".join(struct.pack(">HHH", x * 2000, y * 3000, (x + y) * 1000) for x in range(30)) for y in range(20))


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


png16 = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 30, 20, 16, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
open(os.path.join(out, "rgb16.png"), "wb").write(png16)

# A gAMA chunk of 1.0 (a picture that says its values are linear): does the decoder correct it?
plain = gradient(30, 20)
buffer = io.BytesIO()
plain.save(buffer, format="PNG")
data = buffer.getvalue()
gama = chunk(b"gAMA", struct.pack(">I", 100000))
open(os.path.join(out, "gamma1.png"), "wb").write(data[:33] + gama + data[33:])
open(os.path.join(out, "truncated.png"), "wb").write(open(os.path.join(out, "big_gradient.png"), "rb").read()[:2000])

# JPEG
save("tall.jpg", gradient(200, 600), quality=80)
save("progressive.jpg", gradient(120, 80), quality=85, progressive=True)
save("small.jpg", gradient(48, 32), quality=95, subsampling=0)
save("cmyk.jpg", gradient(50, 30).convert("CMYK"), quality=90)
save("gray.jpg", gradient(40, 24, "L"), quality=90)
exif = Image.Exif()
exif[0x0112] = 6  # Orientation: rotate 90 CW to show
save("exif_rotated.jpg", gradient(200, 100), quality=90, exif=exif.tobytes())

# Other formats
save("image.gif", gradient(30, 20).convert("P"))
save("image.webp", gradient(30, 20), quality=90)
save("image.bmp", gradient(30, 20))
save("image.ico", gradient(32, 32), sizes=[(32, 32)])
save("image.tiff", gradient(30, 20))
open(os.path.join(out, "image.svg"), "w", newline="\n").write('<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="30" height="20" fill="red"/></svg>\n')

random.seed(7)
open(os.path.join(out, "garbage.bin"), "wb").write(bytes(random.randrange(256) for _ in range(500)))
open(os.path.join(out, "empty.bin"), "wb").write(b"")
