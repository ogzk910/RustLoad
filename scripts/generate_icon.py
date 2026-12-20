"""Generate RustLoad icon assets from the vector mark geometry.

Requires Pillow. Run from the repository root:
    python scripts/generate_icon.py
"""

from pathlib import Path
import math

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"

INK = (13, 21, 24, 255)
ICE = (242, 247, 246, 255)
EMBER = (255, 122, 89, 255)
HAIR = (255, 255, 255, 20)

S = 2048  # 32 grid units * 64 px
GRID = 32.0


def g(value: float) -> float:
    return value / GRID * S


def capsule(draw: ImageDraw.ImageDraw, points, fill, width, round_caps=True):
    w = int(round(width))
    pts = [(round(x), round(y)) for x, y in points]
    draw.line(pts, fill=fill, width=w, joint="curve")
    if round_caps:
        r = w / 2.0
        for x, y in (pts[0], pts[-1]):
            draw.ellipse((x - r, y - r, x + r, y + r), fill=fill)


def render():
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    draw.rounded_rectangle((0, 0, S - 1, S - 1), radius=g(7.5), fill=INK)
    draw.rounded_rectangle(
        (g(0.35), g(0.35), S - 1 - g(0.35), S - 1 - g(0.35)),
        radius=g(7.15),
        outline=HAIR,
        width=int(g(0.5)),
    )

    stroke = g(2.65)
    x0, top, bottom = 9.0, 8.4, 15.8
    cx = 15.6
    radius = (bottom - top) / 2.0
    cy = (top + bottom) / 2.0

    capsule(draw, [(g(x0), g(top)), (g(x0), g(24.0))], ICE, stroke)
    capsule(draw, [(g(x0), g(top)), (g(cx), g(top))], ICE, stroke, False)
    capsule(draw, [(g(x0), g(bottom)), (g(cx), g(bottom))], ICE, stroke, False)
    arc = [
        (g(cx) + math.cos(a) * g(radius), g(cy) + math.sin(a) * g(radius))
        for a in [-math.pi / 2 + i * math.pi / 64 for i in range(65)]
    ]
    draw.line([(round(x), round(y)) for x, y in arc], fill=ICE, width=int(round(stroke)), joint="curve")
    tip = (22.8, 23.8)
    capsule(draw, [(g(14.8), g(15.8)), (g(tip[0]), g(tip[1]))], EMBER, stroke)
    capsule(draw, [(g(tip[0]), g(tip[1])), (g(tip[0]), g(19.9))], EMBER, stroke, False)
    capsule(draw, [(g(tip[0]), g(tip[1])), (g(18.9), g(tip[1]))], EMBER, stroke, False)
    for x, y, w in ((tip[0], tip[1], stroke), (tip[0], 19.9, stroke), (18.9, tip[1], stroke)):
        r = w / 2.0
        draw.ellipse((g(x) - r, g(y) - r, g(x) + r, g(y) + r), fill=EMBER)
    return img


def main():
    master = render()
    icon_256 = master.resize((256, 256), Image.LANCZOS)
    icon_256.save(ASSETS / "icon-256.png")
    (ASSETS / "icon-256.rgba").write_bytes(icon_256.tobytes())

    sizes = [(s, s) for s in (256, 128, 64, 48, 32, 24, 20, 16)]
    master.resize((256, 256), Image.LANCZOS).save(
        ASSETS / "icon.ico", format="ICO", sizes=sizes
    )

    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="256" height="256" role="img" aria-label="RustLoad">
  <title>RustLoad</title>
  <rect width="32" height="32" rx="7.5" fill="#0D1518"/>
  <rect x="0.35" y="0.35" width="31.3" height="31.3" rx="7.15" fill="none" stroke="#FFFFFF" stroke-opacity="0.08" stroke-width="0.5"/>
  <path d="M9 8.4 H15.6 A3.7 3.7 0 0 1 15.6 15.8 H9" fill="none" stroke="#F2F7F6" stroke-width="2.65" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M9 8.4 V24" fill="none" stroke="#F2F7F6" stroke-width="2.65" stroke-linecap="round"/>
  <path d="M14.8 15.8 L22.8 23.8 M22.8 23.8 V19.9 M22.8 23.8 H18.9" fill="none" stroke="#FF7A59" stroke-width="2.65" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"""
    (ASSETS / "logo.svg").write_text(svg, encoding="utf-8")
    print("generated icon-256.png, icon-256.rgba, icon.ico, logo.svg")


if __name__ == "__main__":
    main()
