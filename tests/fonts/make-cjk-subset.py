from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset
TEXT = "中文字符漢字日本語你好世界한국어、。"
f = TTFont("NotoSansSC.ttf")
f = instancer.instantiateVariableFont(f, {"wght": 400})
opts = subset.Options()
opts.layout_features = []
opts.hinting = False
opts.name_IDs = ["*"]
opts.notdef_outline = True
s = subset.Subsetter(opts)
s.populate(text=TEXT)
s.subset(f)
name = f["name"]
# A modified font must not carry the reserved names: give it a neutral family.
for rec in list(name.names):
    if rec.nameID in (1, 3, 4, 6, 16, 17, 21, 22):
        name.removeNames(nameID=rec.nameID)
for nid, val in [(1, "Patter Test CJK"), (2, "Regular"), (3, "PatterTestCJK-Regular-subset"), (4, "Patter Test CJK Regular"), (6, "PatterTestCJK-Regular")]:
    name.setName(val, nid, 3, 1, 0x409)
    name.setName(val, nid, 1, 0, 0)
desc = ("Subset of Noto Sans SC (google/fonts, ofl/notosanssc, weight 400) made for patter's "
        "tests with fontTools: only the characters " + TEXT + ". Renamed as the OFL requires.")
name.setName(desc, 10, 3, 1, 0x409)
f.save("PatterTestCJK.ttf")
g = TTFont("PatterTestCJK.ttf")
cm = g.getBestCmap()
print("missing:", [c for c in TEXT if ord(c) not in cm])
print("tables:", sorted(g.keys()), "glyf" in g)
