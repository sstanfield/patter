# Makes tests/fonts/PatterTestEmojiSeq.ttf from Noto Color Emoji 2.048 with
# fontTools 4.69.1, keeping its GSUB ligatures (flags, skin tones, ZWJ
# sequences, keycaps, tag sequences) for the code points below:
#   python make-emoji-seq-subset.py NotoColorEmoji.ttf
import sys
from fontTools.ttLib import TTFont
from fontTools import subset

TEXT = (
    "\U0001F1FA\U0001F1F8\U0001F1EF\U0001F1F5"  # regional indicators U, S, J, P
    "\U0001F44D\U0001F3FD"  # thumbs up, medium skin tone
    "\U0001F468⚕‍️"  # man, staff of Aesculapius, ZWJ, VS16
    "1⃣"  # keycap 1
    "❤\U0001F525"  # heart, fire
    "\U0001F3F3\U0001F308"  # white flag, rainbow
    "\U0001F3F4\U000E0067\U000E0062\U000E0065\U000E006E\U000E007F"  # black flag, tags g b e n, cancel tag
    "\U0001F600"  # grinning face
)

f = TTFont(sys.argv[1])
opts = subset.Options()
opts.layout_features = ["ccmp"]
opts.name_IDs = ["*"]
opts.notdef_outline = True
opts.drop_tables += ["GDEF", "GPOS", "vhea", "vmtx", "FFTM", "DSIG"]
s = subset.Subsetter(opts)
s.populate(text=TEXT)
s.subset(f)
assert "GSUB" in f and "CBDT" in f

family = "Patter Test Emoji Seq"
name = f["name"]
for rec in list(name.names):
    if rec.nameID in (1, 3, 4, 6, 16, 17, 21, 22):
        name.removeNames(nameID=rec.nameID)
for nid, val in [(1, family), (2, "Regular"), (3, "PatterTestEmojiSeq-subset"), (4, family + " Regular"), (6, "PatterTestEmojiSeq")]:
    name.setName(val, nid, 3, 1, 0x409)
name.setName(
    "Subset of Noto Color Emoji 2.048 (github.com/googlefonts/noto-emoji, tag v2.048, fonts/NotoColorEmoji.ttf) "
    "made for patter's tests with fontTools, keeping its GSUB ligatures. Renamed, as the OFL asks of modified fonts.",
    10, 3, 1, 0x409,
)
f.save("PatterTestEmojiSeq.ttf")

g = TTFont("PatterTestEmojiSeq.ttf")
cm = g.getBestCmap()
print("missing:", [hex(ord(c)) for c in TEXT if ord(c) not in cm])
print("glyphs:", len(g.getGlyphOrder()), "tables:", sorted(g.keys()))
