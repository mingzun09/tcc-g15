"""Regenerate the shared application/window/tray artwork with Pillow.

Run: python icons/generate.py
ICO frames are rendered independently so Windows can select a native size.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
FONT = Path("C:/Windows/Fonts/arialbd.ttf")


def render(size: int) -> Image.Image:
    # Supersampling keeps the thermometer and type clean at taskbar/tray sizes.
    scale = 4
    edge = size * scale
    image = Image.new("RGBA", (edge, edge))
    draw = ImageDraw.Draw(image)

    def box(values):
        return tuple(round(value * edge) for value in values)

    def rounded(values, radius, fill):
        draw.rounded_rectangle(box(values), radius=round(radius * edge), fill=fill)

    rounded((0.025, 0.025, 0.975, 0.975), 0.22, "#36566D")
    rounded((0.055, 0.055, 0.945, 0.945), 0.19, "#102839")

    # A bright thermometer remains recognizable even when G15 is only a few pixels tall.
    rounded((0.16, 0.18, 0.32, 0.72), 0.08, "#ECF7FF")
    draw.ellipse(box((0.105, 0.59, 0.375, 0.86)), fill="#ECF7FF")
    rounded((0.215, 0.36, 0.265, 0.74), 0.025, "#FF873B")
    draw.ellipse(box((0.17, 0.655, 0.31, 0.795)), fill="#FF873B")

    font = ImageFont.truetype(str(FONT), round(edge * 0.30))
    label = "G15"
    bounds = draw.textbbox((0, 0), label, font=font)
    label_width = bounds[2] - bounds[0]
    draw.text(
        (round(edge * 0.635 - label_width / 2), round(edge * 0.23) - bounds[1]),
        label,
        font=font,
        fill="#ECF7FF",
    )
    # Cooling fins provide a second, simple signature in the same blue/orange palette.
    for y, end in ((0.57, 0.85), (0.68, 0.79), (0.79, 0.73)):
        rounded((0.44, y, end, y + 0.045), 0.0225, "#40D7EC")
    return image.resize((size, size), Image.Resampling.LANCZOS)


if __name__ == "__main__":
    frames = [render(size) for size in SIZES]
    frames[-1].save(HERE / "gaugeIcon.png")
    # BMP-backed entries work in both Win32 icon APIs and Windows Explorer.
    frames[-1].save(
        HERE / "gaugeIcon.ico",
        sizes=[(size, size) for size in SIZES],
        append_images=frames[:-1],
        bitmap_format="bmp",
    )
    print("Generated gaugeIcon.png and ICO frames:", ", ".join(map(str, SIZES)))
