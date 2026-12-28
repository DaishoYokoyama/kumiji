"""Builds a font from IPA PGothic with only the ASCII art characters and whole-pixel advance widths at 16px.

Usage: python3 fonts/build.py <ipagp.ttf> <output folder>
charset.txt in the output folder lists the characters you want. glyphs.txt is written with those that made it in.
"""
import sys
from fontTools import subset
from fontTools.ttLib import TTFont

EM_PX = 16
FAMILY = "AA Lattice Gothic"

source, out = sys.argv[1], sys.argv[2]
chars = sorted({c for c in open(f"{out}/charset.txt", encoding="utf-8").read() if c != "\n"})

font = TTFont(source)
missing = [c for c in chars if ord(c) not in font.getBestCmap()]
if missing:
    print("Dropped, not in the source font:", "".join(missing))

# Skip glyphs that overflow their advance width by a lot: they would overlap their neighbors.
glyphs, widths, names = font["glyf"], font["hmtx"], font.getBestCmap()
slack = font["head"].unitsPerEm // EM_PX
def overflows(ch):
    glyph = glyphs[names[ord(ch)]]
    return glyph.numberOfContours != 0 and (
        glyph.xMin < -slack or glyph.xMax > widths[names[ord(ch)]][0] + slack
    )
chars = [c for c in chars if c not in missing]
wide = [c for c in chars if overflows(c)]
if wide:
    print("Dropped, overflowing the advance width:", "".join(wide))
chars = [c for c in chars if c not in wide]
with open(f"{out}/glyphs.txt", "w", encoding="utf-8") as f:
    f.write("".join(chars))

options = subset.Options(layout_features=[], name_IDs=["*"], notdef_outline=True, hinting=False)
subsetter = subset.Subsetter(options)
subsetter.populate(text="".join(chars))
subsetter.subset(font)
for table in ("GSUB", "GPOS", "vhea", "vmtx", "kern"):
    if table in font:
        del font[table]

unit = font["head"].unitsPerEm // EM_PX
glyf, hmtx = font["glyf"], font["hmtx"]
for name in font.getGlyphOrder():
    advance, bearing = hmtx[name]
    snapped = max(3, round(advance / unit)) * unit
    # The half-width space is 5px, as in MS PGothic. At 4px, runs of spaces could reach fewer positions.
    if name == font.getBestCmap().get(0x20):
        snapped = 5 * unit
    shift = (snapped - advance) // 2
    glyph = glyf[name]
    if glyph.isComposite():
        for part in glyph.components:
            part.x += shift
    elif glyph.numberOfContours > 0:
        glyph.coordinates.translate((shift, 0))
    glyph.recalcBounds(glyf)
    hmtx[name] = (snapped, getattr(glyph, "xMin", 0) if glyph.numberOfContours else 0)

for record in list(font["name"].names):
    if record.nameID in (1, 4, 16):
        font["name"].setName(FAMILY, record.nameID, record.platformID, record.platEncID, record.langID)
    elif record.nameID == 6:
        font["name"].setName(FAMILY.replace(" ", ""), 6, record.platformID, record.platEncID, record.langID)
    elif record.nameID == 3:
        font["name"].setName(FAMILY + " derived", 3, record.platformID, record.platEncID, record.langID)

font.save(f"{out}/aa-lattice-gothic.ttf")
font.flavor = "woff2"
font.save(f"{out}/aa-lattice-gothic.woff2")
print(len(font.getBestCmap()), "characters")
