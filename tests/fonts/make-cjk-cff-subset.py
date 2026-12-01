# Makes tests/fonts/TFTestCJK.otf: a CID-keyed CFF subset of Noto Sans CJK JP.
# Run: python make-cjk-cff-subset.py NotoSansCJKjp-Regular.otf TFTestCJK.otf
import sys
from fontTools.ttLib import TTFont
from fontTools import subset

TEXT = "Ag1 .…中文字符漢字日本語你好世界、。あいうアイウ한국"
src, dst = sys.argv[1], sys.argv[2]
f = TTFont(src)
opts = subset.Options()
opts.layout_features = []
opts.hinting = True          # keep the stem hints and hint masks: the interpreter must skip them
opts.desubroutinize = False  # keep local and global subroutines
opts.name_IDs = ["*"]
opts.notdef_outline = True
opts.drop_tables += ["BASE", "VORG", "vhea", "vmtx", "GDEF", "GPOS", "GSUB"]
s = subset.Subsetter(opts)
s.populate(text=TEXT)
s.subset(f)
name = f["name"]
# A modified font gets a neutral family name (OFL; the Adobe fonts reserve "Source").
for rec in list(name.names):
    if rec.nameID in (1, 3, 4, 6, 16, 17, 21, 22):
        name.removeNames(nameID=rec.nameID)
for nid, val in [(1, "TF Test CJK"), (2, "Regular"), (3, "TFTestCJK-Regular-subset"), (4, "TF Test CJK Regular"), (6, "TFTestCJK-Regular")]:
    name.setName(val, nid, 3, 1, 0x409)
desc = ("Subset of Noto Sans CJK JP Regular (github.com/notofonts/noto-cjk, Sans/OTF/Japanese) made for "
        "Turbo Ferret's tests with fontTools: only the characters " + TEXT + ". Renamed, as the OFL asks of modified fonts.")
name.setName(desc, 10, 3, 1, 0x409)
f["CFF "].cff.fontNames = ["TFTestCJK-Regular"]
f.save(dst)
g = TTFont(dst)
cm = g.getBestCmap()
td = g["CFF "].cff.topDictIndex[0]
print("missing:", [c for c in TEXT if ord(c) not in cm])
print("tables:", sorted(g.keys()))
print("ROS", getattr(td, "ROS", None), "FDs", len(td.FDArray), "FDSelect format", td.FDSelect.format,
      "global subrs", len(g["CFF "].cff.GlobalSubrs),
      "local subrs", [len(fd.Private.Subrs) if hasattr(fd.Private, "Subrs") else 0 for fd in td.FDArray])
