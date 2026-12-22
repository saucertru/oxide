#!/usr/bin/env python3
"""Draws Oxide's logo files into brand/ and launcher/assets/.

Needs `pip install cairosvg fonttools pillow`.
"""
import io, pathlib

import cairosvg
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
BRAND, ASSETS = ROOT / "brand", ROOT / "launcher/assets"
SHADE, PETAL, CREAM = "#0C1C18", "#F2692E", "#F7EEE0"

# A circle of radius 43 around (50, 46) and a short tail at its lower left.
TAIL = "M12 60 C15 71 14 82 8.5 90.5 C6.5 94 9 97 13 96.3 C24 94.5 33 91 41 86 Z"


def mark(ring=CREAM):
    return (f'<circle cx="50" cy="46" r="43" fill="{PETAL}"/><path fill="{PETAL}" d="{TAIL}"/>'
            f'<circle cx="50" cy="46" r="19.5" fill="none" stroke="{ring}" stroke-width="12"/>')


def svg(width, height, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:g} {height:g}">{body}</svg>'


def icon():
    return svg(100, 100, mark())


def word(text, size, x, baseline, fill):
    font = TTFont(ASSETS / "Bricolage-Title.ttf")
    glyphs, cmap, scale = font.getGlyphSet(), font.getBestCmap(), size / font["head"].unitsPerEm
    out = []
    for char in text:
        pen, glyph = SVGPathPen(glyphs), glyphs[cmap[ord(char)]]
        glyph.draw(pen)
        out.append(f'<path fill="{fill}" transform="translate({x:.2f} {baseline}) scale({scale:.5f} {-scale:.5f})" d="{pen.getCommands()}"/>')
        x += (glyph.width - 0.02 * font["head"].unitsPerEm) * scale
    return "".join(out), x


def logo(background, ink):
    name, end = word("Oxide", 104, 176, 131, ink)
    width = round(end + 44)
    back = f'<rect width="{width}" height="190" rx="36" fill="{background}"/>' if background else ""
    return svg(width, 190, f'{back}<g transform="translate(44 40) scale(1.1)">{mark()}</g>{name}')


def png(source, width):
    return cairosvg.svg2png(bytestring=source.encode(), output_width=width)


def main():
    (BRAND / "oxide-mark.svg").write_text(svg(100, 100, mark()))
    for path in (BRAND / "oxide-icon.svg", ASSETS / "oxide.svg"):
        path.write_text(icon())
    (BRAND / "icon-512.png").write_bytes(png(icon(), 512))
    (ASSETS / "oxide.png").write_bytes(png(icon(), 256))
    for name, background, ink in (("dark", SHADE, CREAM), ("light", CREAM, "#12272A"), ("transparent", None, PETAL)):
        source = logo(background, ink)
        (BRAND / f"oxide-logo-{name}.svg").write_text(source)
        (BRAND / f"oxide-logo-{name}.png").write_bytes(png(source, 1200))
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    pictures = [Image.open(io.BytesIO(png(icon(), size))).convert("RGBA") for size in sizes]
    for path in (BRAND / "oxide.ico", ASSETS / "oxide.ico"):
        pictures[-1].save(path, sizes=[(size, size) for size in sizes], append_images=pictures[:-1])


main()
