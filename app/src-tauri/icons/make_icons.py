"""Render the StackBuilder RS app icon (same geometry as icon.svg) to the files Tauri needs.

Usage (from this folder):  python make_icons.py      (needs Pillow: pip install pillow)
Alternative with the Tauri CLI:  cargo tauri icon icons/icon.svg  (from app/src-tauri)
"""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
SS = 4  # supersampling factor
N = 1024 * SS

BG_TOP, BG_BOTTOM = (0x1C, 0x22, 0x33), (0x0A, 0x0C, 0x12)
BRAND = [(0.0, (0xFF, 0x3D, 0x6E)), (0.45, (0xFF, 0x6B, 0x57)), (1.0, (0xFF, 0xAE, 0x42))]
WOOD, WOOD_DARK = (0xD6, 0xA4, 0x6A, 255), (0xA9, 0x77, 0x3F, 255)

CARTONS = [(376, 204, 272, 232), (224, 452, 272, 232), (528, 452, 272, 232)]
TAPES = [(492, 204, 40, 232), (340, 452, 40, 232), (644, 452, 40, 232)]
SHADES = [(376, 400, 272, 36), (224, 648, 272, 36), (528, 648, 272, 36)]


def box(x, y, w, h):
    return [x * SS, y * SS, (x + w) * SS - 1, (y + h) * SS - 1]


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def brand_at(t):
    for (t0, c0), (t1, c1) in zip(BRAND, BRAND[1:]):
        if t <= t1:
            return lerp(c0, c1, (t - t0) / (t1 - t0))
    return BRAND[-1][1]


def vertical_gradient(top, bottom):
    col = Image.new("RGB", (1, N))
    col.putdata([lerp(top, bottom, y / (N - 1)) for y in range(N)])
    return col.resize((N, N))


def diagonal_gradient(x1, y1, x2, y2):
    # Gradient along (x1,y1)->(x2,y2) in icon units, like the SVG userSpaceOnUse gradient.
    small = 256
    img = Image.new("RGB", (small, small))
    dx, dy = x2 - x1, y2 - y1
    len2 = dx * dx + dy * dy
    px = []
    for j in range(small):
        for i in range(small):
            x, y = (i + 0.5) * 1024 / small, (j + 0.5) * 1024 / small
            t = max(0.0, min(1.0, ((x - x1) * dx + (y - y1) * dy) / len2))
            px.append(brand_at(t))
    img.putdata(px)
    return img.resize((N, N), Image.BILINEAR)


def render():
    img = Image.new("RGBA", (N, N), (0, 0, 0, 0))

    # Rounded-square background with a faint rim.
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box(48, 48, 928, 928), radius=216 * SS, fill=255)
    img.paste(vertical_gradient(BG_TOP, BG_BOTTOM), (0, 0), mask)
    ImageDraw.Draw(img).rounded_rectangle(
        box(48, 48, 928, 928), radius=216 * SS, outline=(255, 255, 255, 26), width=3 * SS
    )

    # Cartons in the brand gradient.
    cmask = Image.new("L", (N, N), 0)
    cd = ImageDraw.Draw(cmask)
    for c in CARTONS:
        cd.rounded_rectangle(box(*c), radius=22 * SS, fill=255)
    img.paste(diagonal_gradient(224, 204, 800, 684), (0, 0), cmask)

    # Tape strips (white 22 %) and bottom shade (black 16 %), clipped to the cartons.
    for rects, rgb, alpha in ((TAPES, (255, 255, 255), 0.22), (SHADES, (0, 0, 0), 0.16)):
        m = Image.new("L", (N, N), 0)
        md = ImageDraw.Draw(m)
        for r in rects:
            md.rectangle(box(*r), fill=round(255 * alpha))
        m = Image.composite(m, Image.new("L", (N, N), 0), cmask)
        img.paste(Image.new("RGBA", (N, N), rgb + (255,)), (0, 0), m)

    # Pallet: deck, blocks, bottom boards.
    d = ImageDraw.Draw(img)
    d.rounded_rectangle(box(196, 700, 632, 44), radius=10 * SS, fill=WOOD)
    for x in (216, 470, 724):
        d.rectangle(box(x, 744, 84, 56), fill=WOOD_DARK)
    d.rounded_rectangle(box(196, 800, 632, 32), radius=8 * SS, fill=WOOD)
    return img


def main():
    big = render().resize((1024, 1024), Image.LANCZOS)
    sizes = {"32x32.png": 32, "64x64.png": 64, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512}
    for name, s in sizes.items():
        big.resize((s, s), Image.LANCZOS).save(HERE / name, optimize=True)
    big.save(HERE / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.save(HERE / "icon.icns")
    print("icons written to", HERE)


if __name__ == "__main__":
    main()
