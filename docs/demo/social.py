#!/usr/bin/env python3
"""Makes social.jpg, the picture GitHub shows for links to the repository. Needs Pillow.

usage: social.py FRAMES BOLD_FONT REGULAR_FONT
FRAMES is the folder of a 3-frame render of cat-lion.mmph.json.
"""
import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

here = Path(__file__).parent
frames, bold, regular = sys.argv[1:]
K = 2  # drawn at twice the size, for smooth lines
W, H = 1280 * K, 640 * K
pairs = json.loads((here / "cat-lion.mmph.json").read_text())["spec"]["pairs"]

card = Image.new("RGB", (W, H), (18, 18, 20))
draw = ImageDraw.Draw(card)
gap = 6 * K
width = (W - 2 * gap) / 3
scale = H / 1000
up = 52 * K  # makes room for the text
for i in range(3):
    t = i / 2
    x0 = round(i * (width + gap))
    # The eyes' centre moves from the cat's to the lion's; keep it in the middle of the panel.
    eyes = sum(p["a"][0] * (1 - t) + p["b"][0] * t for p in pairs[:2]) / 2
    left = min(max(eyes - width / scale / 2, 0), 750 - width / scale)
    box = (left, 0, left + width / scale, 1000)
    picture = Image.open(f"{frames}/frame.{i + 1:04}.png").convert("RGB")
    card.paste(picture.resize((round(width), H), Image.LANCZOS, box=box), (x0, -up))
    for p in pairs[:9]:
        x = x0 + (p["a"][0] * (1 - t) + p["b"][0] * t - left) * scale
        y = (p["a"][1] * (1 - t) + p["b"][1] * t) * scale - up
        for r, w, colour in ((9, 6, (0, 0, 0)), (8, 3, (255, 170, 40))):
            draw.ellipse([x - r * K, y - r * K, x + r * K, y + r * K], outline=colour, width=w * K // 2)

# Darkens towards the bottom, under the text.
shade = Image.new("L", (1, H))
for y in range(H):
    k = min(max((y / H - 0.65) / 0.17, 0), 1)
    shade.putpixel((0, y), round(255 * k * k * (3 - 2 * k)))
card.paste((14, 14, 16), (0, 0, W, H), shade.resize((W, H)))
draw.text((W / 2, 552 * K), "MetaMorphia", font=ImageFont.truetype(bold, 78 * K), fill="white", anchor="ms")
line = "Point-driven image morphing  ·  Desktop app, CLI, OpenFX  ·  Rust"
draw.text((W / 2, 600 * K), line, font=ImageFont.truetype(regular, 29 * K), fill=(222, 222, 226), anchor="ms")
card.resize((1280, 640), Image.LANCZOS).save(here / "social.jpg", quality=92, subsampling=0, optimize=True)
