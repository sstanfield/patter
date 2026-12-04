#!/usr/bin/env python3
"""Writes ligatures.txt: what HarfBuzz makes of code ligatures in the fonts
of fonts/, as one entry per cell, for crates/patter-font/tests/ligatures.rs.

Only the features patter applies (calt, liga, clig; every other default
feature off), the default script and language, left to right. Each word is
shaped alone and with a space on either side (the spaces' own cells left
out). A cell is `=` (its own character's glyph), `-` (nothing: a ligature in
an earlier cell covers it) or a glyph id; `x` for the whole word means the
glyphs do not map onto the cells they came from (patter leaves it as it
was).

    python3 -m venv /tmp/v && /tmp/v/bin/pip install uharfbuzz
    /tmp/v/bin/python make-ligatures.py > ligatures.txt
"""
import os
import sys

import uharfbuzz as hb

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../..")
FONTS = [
    "FiraCode/FiraCode-Regular.ttf",
    "FiraCode/FiraCode-Bold.ttf",
    "JetBrainsMono/JetBrainsMono-Regular.ttf",
    "CascadiaCode/CascadiaCode-Regular.ttf",
    "VictorMono/VictorMono-Regular.ttf",
    "MonaspaceNeon/MonaspaceNeon-Regular.otf",
    "Hack/Hack-Regular.ttf",
]
WORDS = """
-> => == === != !== <= >= <-> <=> |> <| :: ::: // /// /* */ && || ++ -- --> <!--
www 0xFF 0x1 1x2 #{ #[ #( #! #= .. ... ..= ..< ?. ?? >>= <<= =/= ~> <~ ~~ -<< >>-
|||> <||| __ fi fl if(a!=b) x->y a==b foo hello www.example.com ======== --------
<!----> <> </ /> </> [| |] {| |} %% ** *** ;; ;;; !! @_ =<< >=> <=< =>> <<- ->>
:= =: ::= <:< >:> |= =| ||= |-> <-| -|- ==> <== <=| |=> >>> <<< ### #### ##### a::b
println!("{}",x) &&= //= /** **/ i++ --i 0b1010 1_000 Fl Tl fj ff ffi www/ft
""".split()
FEATURES = {"calt": True, "liga": True, "clig": True}
OFF = ["ccmp", "locl", "rlig", "kern", "mark", "mkmk", "rclt", "rvrn", "dlig", "abvm", "blwm", "curs", "dist"]


def shape(font, text):
    buf = hb.Buffer()
    buf.add_codepoints([ord(c) for c in text])
    buf.direction = "ltr"
    buf.script = "Latn"
    buf.language = "en"
    features = dict(FEATURES)
    for f in OFF:
        features[f] = False
    hb.shape(font, buf, features)
    return [(i.codepoint, i.cluster) for i in buf.glyph_infos]


def cells(font, text, nominal):
    glyphs = shape(font, text)
    n = len(text)
    out = [None] * n
    i = 0
    next_cell = 0
    while i < len(glyphs):
        cluster = glyphs[i][1]
        j = i
        while j < len(glyphs) and glyphs[j][1] == cluster:
            j += 1
        end = glyphs[j][1] if j < len(glyphs) else n
        if cluster != next_cell or end <= cluster:
            return None
        span, k = end - cluster, j - i
        if k == span:
            for m in range(k):
                out[cluster + m] = glyphs[i + m][0]
        elif k == 1:
            out[cluster] = glyphs[i][0]
            for m in range(1, span):
                out[cluster + m] = "-"
        else:
            return None
        next_cell = end
        i = j
    if next_cell != n:
        return None
    return ["=" if g == nominal[c] else str(g) for c, g in enumerate(out)]


def main():
    print("# Made by make-ligatures.py with HarfBuzz", hb.version_string(), "(do not edit)")
    for path in FONTS:
        blob = hb.Blob.from_file_path(os.path.join(ROOT, "fonts", path))
        face = hb.Face(blob)
        font = hb.Font(face)
        for word in WORDS:
            for ctx in (False, True):
                text = " " + word + " " if ctx else word
                nominal = [font.get_nominal_glyph(ord(c)) for c in text]
                got = cells(font, text, nominal)
                if got is not None and ctx:
                    if got[0] != "=" or got[-1] != "=":
                        got = None
                    else:
                        got = got[1:-1]
                shown = "x" if got is None else " ".join(got)
                print(f"{path}\t{'ctx' if ctx else 'alone'}\t{word}\t{shown}")


if __name__ == "__main__":
    sys.exit(main())
