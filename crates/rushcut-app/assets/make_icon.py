"""Draws icon.png and icon.ico: `python make_icon.py` (needs Pillow and numpy)."""
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

HERE = Path(__file__).parent
N = 1024
TOP, BOTTOM, RED = (124, 108, 255), (67, 46, 190), (255, 77, 77)


def rounded_triangle(radius):
    """Play symbol with round corners."""
    mask = Image.new("L", (N, N), 0)
    d = ImageDraw.Draw(mask)
    pts = [(372, 318), (372, 706), (708, 512)]
    d.polygon(pts, fill=255)
    for a, b in zip(pts, pts[1:] + pts[:1]):
        d.line([a, b], fill=255, width=radius * 2)
    for x, y in pts:
        d.ellipse([x - radius, y - radius, x + radius, y + radius], fill=255)
    return mask


def draw(small):
    """`small` drops the thin details that blur below 32 px."""
    margin = 24 if small else 56
    t = np.add.outer(np.arange(N) * 0.75, np.arange(N) * 0.25)[..., None] / N
    rgb = np.array(TOP) * (1 - t) + np.array(BOTTOM) * t
    gradient = Image.fromarray(rgb.astype("uint8"), "RGB").convert("RGBA")
    shape = Image.new("L", (N, N), 0)
    box = [margin, margin, N - margin, N - margin]
    ImageDraw.Draw(shape).rounded_rectangle(box, 220, fill=255)
    icon = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    icon.paste(gradient, (0, 0), shape)

    play = rounded_triangle(64 if small else 44)
    # The cut: a slanted gap through the play symbol.
    gap = 70 if small else 46
    ImageDraw.Draw(play).line([(600, 180), (410, 844)], fill=0, width=gap)
    if not small:
        shadow = Image.new("RGBA", (N, N), (20, 10, 70, 0))
        shadow.putalpha(play.filter(ImageFilter.GaussianBlur(22)).point(lambda v: v * 2 // 5))
        icon.alpha_composite(shadow, (0, 16))
    icon.paste((255, 255, 255, 255), (0, 0), play)

    # Record light.
    x, y, r = (790, 234, 118) if small else (776, 248, 74)
    ImageDraw.Draw(icon).ellipse([x - r, y - r, x + r, y + r], fill=RED + (255,))
    return icon


large, small = draw(False), draw(True)
sizes = [256, 128, 64, 48, 32, 24, 20, 16]
frames = [(large if s >= 48 else small).resize((s, s), Image.LANCZOS) for s in sizes]
frames[0].save(HERE / "icon.png", optimize=True)
frames[0].save(HERE / "icon.ico", sizes=[(s, s) for s in sizes], append_images=frames[1:])
