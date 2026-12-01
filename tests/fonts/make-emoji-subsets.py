# Makes the color-glyph test fonts of tests/fonts from Noto Color Emoji (CBDT) and
# Twemoji Mozilla (COLR v0), with fontTools:
#   python make-emoji-subsets.py NotoColorEmoji.ttf Twemoji.Mozilla.ttf
# writes TFTestEmojiCBDT.ttf, TFTestEmojiSbix.ttf (the same PNGs in an `sbix`
# table, two strikes) and TFTestEmojiCOLR.ttf.
import sys
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables import sbixStrike, sbixGlyph
from fontTools import subset

TEXT = "\U0001F600❤\U0001F44D\U0001F980"
noto, twemoji = sys.argv[1], sys.argv[2]

def subset_font(path, text, keep):
    f = TTFont(path)
    opts = subset.Options()
    opts.layout_features = []
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.drop_tables += ["GSUB", "GDEF", "GPOS", "vhea", "vmtx", "FFTM", "DSIG"]
    s = subset.Subsetter(opts)
    s.populate(text=text)
    s.subset(f)
    for t in keep:
        assert t in f, t
    return f

def rename(f, family, desc):
    name = f["name"]
    for rec in list(name.names):
        if rec.nameID in (1, 3, 4, 6, 16, 17, 21, 22):
            name.removeNames(nameID=rec.nameID)
    for nid, val in [(1, family), (2, "Regular"), (3, family.replace(" ", "") + "-subset"), (4, family + " Regular"), (6, family.replace(" ", ""))]:
        name.setName(val, nid, 3, 1, 0x409)
    name.setName(desc, 10, 3, 1, 0x409)

# CBDT: Noto Color Emoji, one strike at 109 pixels per em.
cbdt = subset_font(noto, TEXT, ["CBDT", "CBLC"])
rename(cbdt, "TF Test Emoji CBDT", "Subset of Noto Color Emoji 2.048 (github.com/googlefonts/noto-emoji, tag v2.048, fonts/NotoColorEmoji.ttf) made for Turbo Ferret's tests with fontTools: only " + TEXT + ". Renamed, as the OFL asks of modified fonts.")
cbdt.save("TFTestEmojiCBDT.ttf")

# sbix: the same PNGs in an sbix table with two strikes (the second only for two
# glyphs, one of them a `dupe` of another), instead of CBDT/CBLC.
f = TTFont("TFTestEmojiCBDT.ttf")
strike = f["CBDT"].strikeData[0]
pngs = {}
for gname, g in strike.items():
    g.decompile()
    pngs[gname] = g.imageData
order = f.getGlyphOrder()
sbix = newTable("sbix")
sbix.version, sbix.flags = 1, 1
for ppem, names in [(109, list(pngs)), (300, list(pngs)[:1])]:
    st = sbixStrike.Strike(ppem=ppem, resolution=72)
    for gname in order:
        if gname in names:
            st.glyphs[gname] = sbixGlyph.Glyph(glyphName=gname, graphicType="png ", originOffsetX=-2, originOffsetY=-10, imageData=pngs[gname])
    if ppem == 300:
        # A `dupe`: this glyph uses another's image.
        dupe = sbixGlyph.Glyph(glyphName=list(pngs)[1], graphicType="dupe")
        dupe.referenceGlyphName = list(pngs)[0]
        st.glyphs[list(pngs)[1]] = dupe
    sbix.strikes[ppem] = st
f["sbix"] = sbix
del f["CBDT"], f["CBLC"]
rename(f, "TF Test Emoji Sbix", "The PNG images of TF Test Emoji CBDT (a subset of Noto Color Emoji) in an sbix table, made for Turbo Ferret's tests with fontTools.")
f.save("TFTestEmojiSbix.ttf")

# COLR v0: Twemoji Mozilla.
colr = subset_font(twemoji, TEXT, ["COLR", "CPAL", "glyf"])
rename(colr, "TF Test Emoji COLR", "Subset of Twemoji Mozilla 0.7.0 (github.com/mozilla/twemoji-colr, release v0.7.0) made for Turbo Ferret's tests with fontTools: only " + TEXT + ". Emoji art from Twemoji, Copyright Twitter, Inc and other contributors, CC-BY 4.0.")
colr.save("TFTestEmojiCOLR.ttf")

for path in ["TFTestEmojiCBDT.ttf", "TFTestEmojiSbix.ttf", "TFTestEmojiCOLR.ttf"]:
    g = TTFont(path)
    cm = g.getBestCmap()
    print(path, "missing:", [hex(ord(c)) for c in TEXT if ord(c) not in cm], sorted(g.keys()))
g = TTFont("TFTestEmojiCOLR.ttf")
print("COLR version", g["COLR"].version, "base glyphs", len(g["COLR"].ColorLayers), "palettes", len(g["CPAL"].palettes))
g = TTFont("TFTestEmojiCBDT.ttf")
print("CBLC sizes", [(s.bitmapSizeTable.ppemX, s.bitmapSizeTable.bitDepth, [(st.indexFormat, st.imageFormat) for st in s.indexSubTables]) for s in g["CBLC"].strikes])
