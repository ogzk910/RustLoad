"""Generate RustLoad app icon assets from the Flow brand mark.

Requires Pillow. Run from the repository root:
    python scripts/generate_icon.py

The canonical vector masters live in assets/brand/. This script builds the
rounded app-icon tile used by the window, tray and executable resources.
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"

INK = (11, 11, 12, 255)
ICE = (245, 245, 245, 255)
EMBER = (255, 92, 54, 255)

S = 2048
GRID = 32.0
MARK_SCALE = 0.85

LEFT = [(12, 4), (19, 4), (9, 28), (2, 28)]
ACCENT_A = [(23, 4), (30, 4), (22, 22), (13, 28)]
ACCENT_B = [(22, 22), (30, 22), (30, 28), (13, 28)]


def g(value: float) -> float:
    return value / GRID * S


def mark_xy(point):
    x, y = point
    x = 16 + (x - 16) * MARK_SCALE
    y = 16 + (y - 16) * MARK_SCALE
    return (g(x), g(y))


def render():
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((0, 0, S - 1, S - 1), radius=g(7.5), fill=INK)
    draw.polygon([mark_xy(p) for p in LEFT], fill=ICE)
    draw.polygon([mark_xy(p) for p in ACCENT_A], fill=EMBER)
    draw.polygon([mark_xy(p) for p in ACCENT_B], fill=EMBER)
    return img


def svg_points(points):
    return " ".join(f"{x:.3f},{y:.3f}" for x, y in (mark_xy_svg(p) for p in points))


def mark_xy_svg(point):
    x, y = point
    return (16 + (x - 16) * MARK_SCALE, 16 + (y - 16) * MARK_SCALE)


def main():
    master = render()
    icon_256 = master.resize((256, 256), Image.LANCZOS)
    icon_256.save(ASSETS / "icon-256.png")
    (ASSETS / "icon-256.rgba").write_bytes(icon_256.tobytes())

    sizes = [(s, s) for s in (256, 128, 64, 48, 32, 24, 20, 16)]
    master.resize((256, 256), Image.LANCZOS).save(
        ASSETS / "icon.ico", format="ICO", sizes=sizes
    )

    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="256" height="256" role="img" aria-label="RustLoad">
  <title>RustLoad</title>
  <rect width="32" height="32" rx="7.5" fill="#0B0B0C"/>
  <polygon points="{svg_points(LEFT)}" fill="#F5F5F5"/>
  <polygon points="{svg_points(ACCENT_A)}" fill="#FF5C36"/>
  <polygon points="{svg_points(ACCENT_B)}" fill="#FF5C36"/>
</svg>
"""
    (ASSETS / "logo.svg").write_text(svg, encoding="utf-8")
    print("generated icon-256.png, icon-256.rgba, icon.ico, logo.svg")


if __name__ == "__main__":
    main()
