# Draws the 月亮岛 (MoonIsland) icon: a deep aurora-ink rounded tile with a
# luminous violet crescent moon above a cyan island arc, and a dark island pill
# near the top with a cyan light at its right end.
# Writes res/moonisland.ico (every size Windows asks for, each drawn on its own
# so small ones stay crisp) and the package logos.
#
#   python scripts/make-icon.py
import os

from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
SS = 8  # supersampling

TOP = (30, 24, 58)       # #1E183A aurora ink
BOTTOM = (10, 8, 20)     # #0A0814 deep void
VIOLET = (124, 92, 255)  # #7C5CFF
CYAN = (0, 240, 208)     # #00F0D0
PILL = (8, 7, 16)


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def draw(size):
    n = size * SS
    pad = max(1, round(size * 0.05)) * SS if size >= 24 else SS // 2
    tile = (pad, pad, n - pad, n - pad)
    w = tile[2] - tile[0]
    radius = round(w * 0.24)

    # Diagonal deep-ink gradient, clipped to the rounded tile.
    ramp = Image.linear_gradient("L").resize((n, n))
    diag = Image.blend(ramp, ramp.transpose(Image.Transpose.ROTATE_90), 0.5)
    grad = Image.composite(
        Image.new("RGBA", (n, n), BOTTOM + (255,)),
        Image.new("RGBA", (n, n), TOP + (255,)),
        diag,
    )
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle(tile, radius, fill=255)
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    img.paste(grad, (0, 0), mask)

    # Aurora glows: violet top-left, cyan bottom-right, kept soft.
    glow = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glow)
    gd.ellipse((tile[0] - w // 4, tile[1] - w // 3, tile[0] + w // 2, tile[1] + w // 3), fill=VIOLET + (110,))
    gd.ellipse((tile[2] - w // 2, tile[3] - w // 3, tile[2] + w // 4, tile[3] + w // 4), fill=CYAN + (80,))
    glow = glow.filter(ImageFilter.GaussianBlur(w * 0.11))
    clipped = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    clipped.paste(glow, (0, 0), mask)
    img = Image.alpha_composite(img, clipped)

    d = ImageDraw.Draw(img)

    # The island: a dark pill hanging near the top, with its cyan light.
    pw, ph = round(w * 0.60), max(round(w * 0.17), 3 * SS)
    px0 = tile[0] + (w - pw) // 2
    py0 = tile[1] + round(w * 0.14)
    d.rounded_rectangle((px0, py0, px0 + pw, py0 + ph), ph // 2, fill=PILL + (255,))
    d.rounded_rectangle((px0, py0, px0 + pw, py0 + ph), ph // 2, outline=VIOLET + (120,), width=max(1, SS // 2))
    if size >= 20:
        r = round(ph * 0.24)
        cx, cy = px0 + pw - ph // 2, py0 + ph // 2
        d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=CYAN + (255,))

    # A luminous crescent moon above a cyan island arc below the pill.
    if size >= 20:
        cx, cy = tile[0] + w // 2, tile[1] + round(w * 0.58)
        r = round(w * 0.17)
        moon = Image.new("RGBA", (n, n), (0, 0, 0, 0))
        md = ImageDraw.Draw(moon)
        md.ellipse((cx - r, cy - r, cx + r, cy + r), fill=VIOLET + (245,))
        cut = round(r * 0.36)
        md.ellipse((cx - r + cut, cy - r - cut // 2, cx + r + cut, cy + r - cut // 2),
                   fill=(0, 0, 0, 0))
        img = Image.alpha_composite(img, moon)
        d = ImageDraw.Draw(img)
        if size >= 32:
            sx, sy = cx + round(w * 0.17), cy - round(w * 0.15)
            sr = round(w * 0.035)
            d.ellipse((sx - sr, sy - sr, sx + sr, sy + sr), fill=CYAN + (245,))
    if size >= 32:
        iy = tile[1] + round(w * 0.83)
        half = round(w * 0.29)
        d.arc((tile[0] + w // 2 - half, iy - round(w * 0.13),
               tile[0] + w // 2 + half, iy + round(w * 0.13)),
              190, 350, fill=CYAN + (225,), width=max(1, SS))

    # Fine luminous rim around the tile.
    d.rounded_rectangle(tile, radius, outline=lerp(VIOLET, CYAN, 0.45) + (140,), width=max(1, SS // 2))
    return img.resize((size, size), Image.LANCZOS)


def main():
    frames = [draw(s) for s in ICO_SIZES]
    big = frames[-1]
    big.save(os.path.join(ROOT, "res", "moonisland.ico"), sizes=[(s, s) for s in ICO_SIZES], append_images=frames[:-1])
    assets = os.path.join(ROOT, "package", "content", "Assets")
    draw(150).save(os.path.join(assets, "logo.png"))
    draw(256).save(os.path.join(assets, "logo44.png"))
    store()
    print("icon written:", ICO_SIZES)


def store():
    """The Microsoft Store package's logos, each at the sizes Windows asks for."""
    to = os.path.join(ROOT, "package", "store", "Assets")
    os.makedirs(to, exist_ok=True)
    for name, size in [("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150)]:
        for scale in (100, 200):
            draw(size * scale // 100).save(os.path.join(to, f"{name}.scale-{scale}.png"))
    for size in (16, 20, 24, 32, 40, 48, 64, 256):
        for kind in ("", "_altform-unplated", "_altform-lightunplated"):
            draw(size).save(os.path.join(to, f"Square44x44Logo.targetsize-{size}{kind}.png"))


if __name__ == "__main__":
    main()
