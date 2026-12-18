#!/usr/bin/env python3
"""Render the GaleDeck application icon from one vector-like master.

The mark is a turbine-housing "G" in steel blue on a graphite instrument tile.
Requires Pillow. Run from the repository root:
    python assets/render_icon.py
Then compile assets/galedeck.rc with the Windows SDK resource compiler.
"""
from __future__ import annotations

import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter


ROOT = Path(__file__).resolve().parent
DESIGN = 1024
MASTER = 4096
SCALE = MASTER / DESIGN


def px(value: float) -> int:
    return round(value * SCALE)


def box(x0: float, y0: float, x1: float, y1: float) -> tuple[int, int, int, int]:
    return px(x0), px(y0), px(x1), px(y1)


def vertical_gradient(top: tuple[int, int, int], bottom: tuple[int, int, int]) -> Image.Image:
    strip = Image.new("RGBA", (1, MASTER))
    strip.putdata(
        [
            tuple(round(a + (b - a) * y / (MASTER - 1)) for a, b in zip(top, bottom)) + (255,)
            for y in range(MASTER)
        ]
    )
    return strip.resize((MASTER, MASTER), Image.Resampling.NEAREST)


def render_master() -> Image.Image:
    canvas = Image.new("RGBA", (MASTER, MASTER), (0, 0, 0, 0))

    # Quiet graphite instrument tile. Rounded corners and a narrow cool rim keep
    # it legible on both dark taskbars and light Explorer backgrounds.
    tile_mask = Image.new("L", (MASTER, MASTER), 0)
    ImageDraw.Draw(tile_mask).rounded_rectangle(box(42, 42, 982, 982), radius=px(218), fill=255)
    tile = vertical_gradient((40, 52, 64), (14, 21, 28))
    rim = Image.new("RGBA", (MASTER, MASTER), (0, 0, 0, 0))
    ImageDraw.Draw(rim).rounded_rectangle(
        box(42, 42, 982, 982), radius=px(218), outline=(105, 130, 149, 255), width=px(9)
    )
    tile.alpha_composite(rim)
    canvas.paste(tile, (0, 0), tile_mask)

    # A thick circular housing with a cut on the right, a horizontal gauge arm
    # and a short descending stem form the G. All three are one silhouette.
    cx = cy = 512.0
    outer_r = 304.0
    inner_r = 176.0
    stroke = 128.0
    emblem = Image.new("L", (MASTER, MASTER), 0)
    draw = ImageDraw.Draw(emblem)
    draw.ellipse(box(cx - outer_r, cy - outer_r, cx + outer_r, cy + outer_r), fill=255)
    draw.ellipse(box(cx - inner_r, cy - inner_r, cx + inner_r, cy + inner_r), fill=0)

    # Open the right-hand side of the housing. The opening is deliberately a
    # little wider than the arm so the negative space survives at 16 px.
    # Extend well beyond the ring: a short triangle would leave a crescent of
    # the housing outside its chord on the far right.
    reach = 700.0
    wedge = [(cx, cy)]
    for angle in (-31.0, 28.0):
        theta = math.radians(angle)
        wedge.append((cx + reach * math.cos(theta), cy + reach * math.sin(theta)))
    draw.polygon([(px(x), px(y)) for x, y in wedge], fill=0)

    # Gauge arm and descending stem, with round caps. Coordinates are kept on
    # the pixel grid to avoid asymmetrical raster edges in the final master.
    arm_x, arm_y, arm_end, stem_y = 568.0, 500.0, 752.0, 632.0
    draw.line([(px(arm_x), px(arm_y)), (px(arm_end), px(arm_y))], fill=255, width=px(stroke))
    draw.line([(px(arm_end), px(arm_y)), (px(arm_end), px(stem_y))], fill=255, width=px(stroke))
    radius = px(stroke / 2)
    for x, y in ((arm_x, arm_y), (arm_end, arm_y), (arm_end, stem_y)):
        draw.ellipse((px(x) - radius, px(y) - radius, px(x) + radius, px(y) + radius), fill=255)

    # Restrained contact shadow, then a single steel-blue family for the mark.
    shadow = emblem.filter(ImageFilter.GaussianBlur(px(11)))
    shadow_layer = Image.new("RGBA", (MASTER, MASTER), (0, 0, 0, 0))
    shadow_layer.putalpha(shadow.point(lambda value: round(value * 0.40)))
    canvas.alpha_composite(shadow_layer, (0, px(11)))

    steel = vertical_gradient((172, 222, 245), (94, 164, 202))
    canvas.paste(steel, (0, 0), emblem)
    return canvas


def main() -> None:
    master = render_master()
    master.resize((1024, 1024), Image.Resampling.LANCZOS).save(ROOT / "galedeck-1024.png")
    sizes = [(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48),
             (64, 64), (96, 96), (128, 128), (256, 256)]
    master.save(ROOT / "galedeck.ico", format="ICO", sizes=sizes, bitmap_format="png")
    print(f"rendered {ROOT / 'galedeck.ico'} ({', '.join(str(w) for w, _ in sizes)} px)")


if __name__ == "__main__":
    main()
