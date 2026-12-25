# Draws the 月亮岛 (MoonIsland) icon: a deep aurora-ink rounded tile with the
# dark Dynamic Island pill, two glowing cyan indicator dots, and a refined
# violet-to-cyan crescent moon. No horizon arc.
# Writes res/moonisland.ico (every size Windows asks for, drawn independently so
# small ones stay crisp) and the package / Store logos.
#
#   python scripts/make-icon.py
import os

from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
SS = 8  # supersampling

TOP = (38, 27, 72)       # #261B48 aurora ink (top-left)
BOTTOM = (8, 7, 17)      # #080711 deep void (bottom-right)
PILL = (5, 5, 11)        # #05050B island pill
VIOLET = (186, 158, 255) # #BA9EFF moon upper horn
MID = (139, 92, 246)     # #8B5CF6 moon belly
CYAN = (72, 224, 240)    # #48E0F0 moon lower horn
DOT = (34, 232, 210)     # #22E8D2 status dots
GLOW = (124, 92, 255)    # #7C5CFF


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def gradient(n, a, b, diagonal=True):
    ramp = Image.linear_gradient("L").resize((n, n))
    if diagonal:
        ramp = Image.blend(ramp, ramp.transpose(Image.Transpose.ROTATE_90), 0.35)
    return Image.composite(
        Image.new("RGBA", (n, n), b + (255,)),
        Image.new("RGBA", (n, n), a + (255,)),
        ramp,
    )


def draw(size):
    n = size * SS
    pad = max(1, round(size * 0.04)) * SS if size >= 24 else SS // 2
    tile = (pad, pad, n - pad, n - pad)
    w = tile[2] - tile[0]
    radius = round(w * 0.225)

    # Deep ink gradient, clipped to the rounded tile.
    grad = gradient(n, TOP, BOTTOM)
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle(tile, radius, fill=255)
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    img.paste(grad, (0, 0), mask)

    def glow_layer(color, alpha, boxes, blur):
        layer = Image.new("RGBA", (n, n), (0, 0, 0, 0))
        ld = ImageDraw.Draw(layer)
        for box in boxes:
            ld.ellipse(box, fill=color + (alpha,))
        layer = layer.filter(ImageFilter.GaussianBlur(blur))
        out = Image.new("RGBA", (n, n), (0, 0, 0, 0))
        out.paste(layer, (0, 0), mask)
        return out

    # Soft aurora bloom behind the moon.
    mx, my = tile[0] + round(w * 0.46), tile[1] + round(w * 0.60)
    mr = round(w * 0.22)
    img = Image.alpha_composite(img, glow_layer(GLOW, 105, [(mx - mr, my - mr, mx + mr, my + mr)], w * 0.13))

    # The Dynamic Island pill near the top, with a glowing cyan dot.
    pill = (tile[0] + round(w * 0.17), tile[1] + round(w * 0.15),
            tile[0] + round(w * 0.83), tile[1] + round(w * 0.32))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle(pill, (pill[3] - pill[1]) // 2, fill=PILL + (255,),
                        outline=lerp(VIOLET, CYAN, 0.4) + (38,), width=max(1, SS // 3))
    dot1 = (tile[0] + round(w * 0.75), (pill[1] + pill[3]) // 2)
    r1 = round(w * 0.036)
    img = Image.alpha_composite(img, glow_layer(DOT, 130, [(dot1[0] - r1, dot1[1] - r1, dot1[0] + r1, dot1[1] + r1)], w * 0.045))
    d = ImageDraw.Draw(img)
    d.ellipse((dot1[0] - r1, dot1[1] - r1, dot1[0] + r1, dot1[1] + r1), fill=DOT + (255,))

    # A smaller second status dot just below the island.
    dot2 = (tile[0] + round(w * 0.75), tile[1] + round(w * 0.425))
    r2 = round(w * 0.025)
    img = Image.alpha_composite(img, glow_layer(DOT, 110, [(dot2[0] - r2, dot2[1] - r2, dot2[0] + r2, dot2[1] + r2)], w * 0.035))
    d = ImageDraw.Draw(img)
    d.ellipse((dot2[0] - r2, dot2[1] - r2, dot2[0] + r2, dot2[1] + r2), fill=DOT + (240,))

    # A graceful crescent: smooth tapered horns, tilted to open toward the
    # upper-right, with a violet-to-cyan gradient along its length.
    R = round(w * 0.215)
    moon_mask = Image.new("L", (n, n), 0)
    md = ImageDraw.Draw(moon_mask)
    md.ellipse((mx - R, my - R, mx + R, my + R), fill=255)
    # Offset the cut circle up-right and slightly larger for refined thin horns.
    cut_r = round(R * 0.96)
    cut_x = mx + round(R * 0.40)
    cut_y = my - round(R * 0.28)
    md.ellipse((cut_x - cut_r, cut_y - cut_r, cut_x + cut_r, cut_y + cut_r), fill=0)
    # Gentle tilt so the crescent cradles the island dots.
    moon_mask = moon_mask.rotate(12, resample=Image.Resampling.BICUBIC, center=(mx, my))

    # Three-stop gradient along the crescent (upper horn -> belly -> lower horn).
    ramp = Image.linear_gradient("L").resize((n, n))
    ramp = ramp.rotate(28, resample=Image.Resampling.BILINEAR, center=(mx, my))
    stops = [(0.0, VIOLET), (0.5, MID), (1.0, CYAN)]
    channels = []
    for ch in range(3):
        lut = []
        for v in range(256):
            t = v / 255.0
            color = stops[-1][1]
            for i in range(len(stops) - 1):
                t0, c0 = stops[i]
                t1, c1 = stops[i + 1]
                if t <= t1:
                    color = lerp(c0, c1, (t - t0) / (t1 - t0))
                    break
            lut.append(color[ch])
        channels.append(ramp.point(lut))
    channels.append(Image.new("L", (n, n), 255))
    fill = Image.merge("RGBA", channels)

    # Soft halo and a crisp lit edge.
    halo = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    halo.paste(GLOW + (140,), (0, 0), moon_mask.filter(ImageFilter.GaussianBlur(w * 0.032)))
    img = Image.alpha_composite(img, halo)
    img.paste(fill, (0, 0), moon_mask)

    # Fine luminous rim around the tile.
    d = ImageDraw.Draw(img)
    d.rounded_rectangle(tile, radius, outline=lerp(VIOLET, CYAN, 0.45) + (85,), width=max(1, SS // 3))
    return img.resize((size, size), Image.LANCZOS)


def main():
    frames = [draw(s) for s in ICO_SIZES]
    big = frames[-1]
    # BMP/DIB frames: Windows' LoadIconW and Explorer taskbar render these at
    # every size; PNG-compressed ICO frames turn into a blank grey square.
    big.save(os.path.join(ROOT, "res", "moonisland.ico"), sizes=[(s, s) for s in ICO_SIZES], append_images=frames[:-1], bitmap_format="bmp")
    big.save(os.path.join(ROOT, "res", "moonisland-preview.png"))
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
