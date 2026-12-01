# Makes tests/fonts/PatterTestDevanagari.ttf and PatterTestSymbols.ttf with
# fontTools 4.69.1:
#   python make-script-subsets.py NotoSansDevanagari[wdth,wght].ttf SymbolsNerdFontMono-Regular.ttf
# Devanagari: Noto Sans Devanagari (google/fonts, ofl/notosansdevanagari),
# instanced at weight 400, width 100, without layout tables (patter does not
# shape). Symbols: glyphs of Symbols Nerd Font Mono 3.4.0 (Nerd Fonts) that
# come from Powerline (U+E0A0 to U+E0A2) and Nerd Fonts' own Powerline Extra
# set (U+E0B4, U+E0B6, U+E0C0), all MIT.
import sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset

def make(src, text, family, desc, out, axes=None):
    f = TTFont(src)
    if axes:
        f = instancer.instantiateVariableFont(f, axes)
    opts = subset.Options()
    opts.layout_features = []
    opts.hinting = False
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.drop_tables += ["GSUB", "GPOS", "GDEF", "STAT", "DSIG"]
    s = subset.Subsetter(opts)
    s.populate(text=text)
    s.subset(f)
    name = f["name"]
    for rec in list(name.names):
        if rec.nameID in (1, 3, 4, 6, 16, 17, 21, 22, 25):
            name.removeNames(nameID=rec.nameID)
    ps = family.replace(" ", "")
    for nid, val in [(1, family), (2, "Regular"), (3, ps + "-Regular-subset"), (4, family + " Regular"), (6, ps + "-Regular")]:
        name.setName(val, nid, 3, 1, 0x409)
        name.setName(val, nid, 1, 0, 0)
    name.setName(desc, 10, 3, 1, 0x409)
    f.save(out)
    g = TTFont(out)
    cm = g.getBestCmap()
    print(out, "missing:", [hex(ord(c)) for c in text if ord(c) not in cm], "glyphs:", len(g.getGlyphOrder()))

DEVANAGARI = "नमस्ते हिन्दी दुनिया"
make(sys.argv[1], DEVANAGARI, "Patter Test Devanagari",
     "Subset of Noto Sans Devanagari (google/fonts, ofl/notosansdevanagari, weight 400, width 100) made for patter's "
     "tests with fontTools: only the characters " + DEVANAGARI + ". Renamed as the OFL requires.",
     "PatterTestDevanagari.ttf", {"wght": 400, "wdth": 100})
SYMBOLS = ""
make(sys.argv[2], SYMBOLS, "Patter Test Symbols",
     "Subset of Symbols Nerd Font Mono 3.4.0 (github.com/ryanoasis/nerd-fonts) made for patter's tests with "
     "fontTools: the Powerline and Powerline Extra glyphs U+E0A0-E0A2, U+E0B4, U+E0B6, U+E0C0 (MIT).",
     "PatterTestSymbols.ttf")
