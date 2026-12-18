#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Generates the artwork of the desktop installers from the brand design (see make_brand.py).
Needs: rsvg-convert (librsvg), Pillow, and on macOS tiffutil (part of macOS) for the Retina DMG background.
Run:  python3 brand/make_installer_art.py
Reads ui/logo.svg (the word mark, already as outlines, so no font is needed).
Writes app/installer/:
  dmg-background.tiff   macOS disk image window, 660 x 400 points, 1x and 2x in one file (Retina)
  nsis-sidebar.bmp      Windows installer Welcome / Finish pages, 164 x 314
  nsis-header.bmp       Windows installer header of the other pages, 150 x 57
The layout numbers here must match app/tauri.conf.json > bundle > macOS > dmg."""
import io, math, re, shutil, subprocess, sys, pathlib, tempfile
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "app/installer"
GREEN, GREEN_DEEP, PAPER, FOLD = "#2f5d50", "#24493f", "#fafaf8", "#cfe0d9"

# DMG window: must match tauri.conf.json (windowSize, appPosition, applicationFolderPosition)
DMG_W, DMG_H = 660, 400
APP_X, APPS_X, ICON_Y = 180, 480, 180

def notes_glyph(paper=PAPER, ink=GREEN, fold=FOLD):
    """The notes icon (same drawing as make_brand.py, 1024 grid)."""
    return f'''<path d="M308 190H614L764 340V786a48 48 0 0 1-48 48H308a48 48 0 0 1-48-48V238a48 48 0 0 1 48-48Z" fill="{paper}"/>
<path d="M614 190V292a48 48 0 0 0 48 48H764Z" fill="{fold}"/>
<rect x="340" y="420" width="232" height="38" rx="19" fill="{ink}"/>
<rect x="340" y="520" width="344" height="30" rx="15" fill="{ink}" opacity=".55"/>
<rect x="340" y="596" width="344" height="30" rx="15" fill="{ink}" opacity=".55"/>
<rect x="340" y="672" width="214" height="30" rx="15" fill="{ink}" opacity=".55"/>'''

def word_mark(fill):
    """The letters of ui/logo.svg (outlines), recoloured; drawn in the box x 320..1269, y 100..245."""
    svg = (ROOT / "ui/logo.svg").read_text()
    letters = svg.split("</g>", 1)[1].rsplit("</svg>", 1)[0]
    return re.sub(r'fill="#[0-9a-fA-F]{3,6}"', f'fill="{fill}"', letters)

def render(svg, w, h):
    out = subprocess.run(["rsvg-convert", "-w", str(w), "-h", str(h)], input=svg.encode(),
                         capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(out)).convert("RGBA")

def flat(img, bg):
    base = Image.new("RGBA", img.size, bg); base.alpha_composite(img); return base.convert("RGB")

# ---------------------------------------------------------------- macOS disk image background
def dmg_svg():
    # a gentle arrow from the app to the Applications folder; nothing else competes with the two icons
    x0, x1, y = APP_X + 86, APPS_X - 86, ICON_Y
    cx, cy = (x0 + x1) / 2, y - 32                       # curve control point; the head follows the curve's end
    dx, dy = x1 - cx, y - cy; n = math.hypot(dx, dy); dx, dy = dx / n, dy / n
    head = []
    for a in (0.6, -0.6):                                # two barbs, about 34 degrees off the line
        c, s = math.cos(a), math.sin(a)
        head.append((x1 - 18 * (dx * c - dy * s), y - 18 * (dx * s + dy * c)))
    (hx0, hy0), (hx1, hy1) = head
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {DMG_W} {DMG_H}">
<defs>
  <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#fcfcfa"/><stop offset="1" stop-color="#eef3f0"/>
  </linearGradient>
</defs>
<rect width="{DMG_W}" height="{DMG_H}" fill="url(#bg)"/>
<g fill="none" stroke="{GREEN}" stroke-width="5" stroke-linecap="round" stroke-linejoin="round" opacity=".8">
  <path d="M{x0} {y} Q{cx} {cy} {x1} {y}"/>
  <path d="M{hx0:.1f} {hy0:.1f} L{x1} {y} L{hx1:.1f} {hy1:.1f}"/>
</g>
<svg x="{DMG_W / 2 - 52}" y="{DMG_H - 82}" width="104" height="16" viewBox="320 100 949 145">{word_mark("#9aa8a2")}</svg>
</svg>'''

def make_dmg():
    svg = dmg_svg()
    with tempfile.TemporaryDirectory() as t:
        one, two = pathlib.Path(t, "bg.png"), pathlib.Path(t, "bg@2x.png")
        flat(render(svg, DMG_W, DMG_H), "white").save(one, dpi=(72, 72))
        flat(render(svg, DMG_W * 2, DMG_H * 2), "white").save(two, dpi=(144, 144))
        if shutil.which("tiffutil"):
            # one TIFF with both sizes: Finder picks the sharp one on Retina screens
            subprocess.run(["tiffutil", "-cathidpicheck", str(one), str(two), "-out", str(OUT / "dmg-background.tiff")],
                           check=True, capture_output=True)
        else:
            sys.exit("tiffutil not found: run this on macOS (it combines the 1x and 2x DMG backgrounds)")

# ---------------------------------------------------------------- Windows installer (NSIS) bitmaps
def sidebar_svg(w=164, h=314):
    icon = 92
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
<defs>
  <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="{GREEN}"/><stop offset="1" stop-color="{GREEN_DEEP}"/>
  </linearGradient>
</defs>
<rect width="{w}" height="{h}" fill="url(#bg)"/>
<svg x="{(w - icon) / 2}" y="78" width="{icon}" height="{icon}" viewBox="200 150 624 724">{notes_glyph()}</svg>
<svg x="17" y="196" width="130" height="20" viewBox="320 100 949 145">{word_mark("#f3f6f4")}</svg>
</svg>'''

def header_svg(w=150, h=57):
    icon = 40
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
<rect width="{w}" height="{h}" fill="#ffffff"/>
<svg x="{w - icon - 10}" y="{(h - icon) / 2}" width="{icon}" height="{icon}" viewBox="0 0 1024 1024">
  <rect width="1024" height="1024" rx="228" fill="{GREEN}"/>{notes_glyph()}</svg>
</svg>'''

def make_nsis():
    # 24-bit BMP, the format NSIS shows on every Windows version
    flat(render(sidebar_svg(), 164, 314), GREEN).save(OUT / "nsis-sidebar.bmp")
    flat(render(header_svg(), 150, 57), "white").save(OUT / "nsis-header.bmp")

if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    make_dmg(); make_nsis()
    print("installer art written to", OUT.relative_to(ROOT))
