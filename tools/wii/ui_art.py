"""The letters, the logo and the bug icon of the Wii app's own screens: wii/art/ui.bin, linked in as it is.

    python tools/wii/ui_art.py        (Pillow) write it again after a change of the font or a picture

The logo: 96 x 96 RGBA. Then every character 32-126 at 15 px, then at 21 px: its width, then 25 x 30 grey values.
Last the launcher's bug icon (Material's BugReportOutlined), 24 x 24 grey values.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[2]
FONT = ROOT / "dolphin/Data/Sys/Resources/NotoSans-Regular.ttf"      # SIL Open Font License
LOGO = ROOT / "launcher/src/renderer/app/shell/images/logo.png"
BUG = ROOT / "wii/art/bug.png"
W, H = 25, 30


def main() -> None:
    logo = Image.open(LOGO).convert("RGBA")
    side = max(logo.size)
    square = Image.new("RGBA", (side, side))
    square.paste(logo, ((side - logo.width) // 2, (side - logo.height) // 2))
    out = bytearray(square.resize((96, 96), Image.LANCZOS).tobytes())
    for size in 15, 21:
        font = ImageFont.truetype(str(FONT), size)
        base = {15: 17, 21: 23}[size]
        for code in range(32, 127):
            cell = Image.new("L", (W, H))
            ImageDraw.Draw(cell).text((1, base), chr(code), 255, font, anchor="ls")
            out.append(min(W, round(font.getlength(chr(code)))))
            out += cell.tobytes()
    out += Image.open(BUG).convert("L").tobytes()
    (ROOT / "wii/art/ui.bin").write_bytes(out)
    print(len(out), "bytes")


if __name__ == "__main__":
    main()
