# Test fonts

Fonts used by the font and rendering tests (golden images). Each has its
licence next to it.

| File | What | Licence |
|---|---|---|
| `DejaVuSansMono.ttf`, `DejaVuSansMono-Bold.ttf` | DejaVu Sans Mono 2.37, unmodified, from `dejavu-fonts-ttf-2.37.tar.bz2` (github.com/dejavu-fonts/dejavu-fonts, release `version_2_37`, SHA-256 `fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7`) | `LICENSE-DejaVu.txt` (Bitstream Vera licence plus public-domain changes) |
| `PatterTestCJK.ttf` | A subset of Noto Sans SC (github.com/google/fonts, `ofl/notosanssc/NotoSansSC[wght].ttf`), instanced at weight 400, reduced to the characters `中文字符漢字日本語你好世界、。`, renamed "Patter Test CJK" (the OFL forbids reserved names in modified fonts). Made by `make-cjk-subset.py` with fontTools | `LICENSE-PatterTestCJK.txt` (SIL Open Font License 1.1) |
| `TFTestCJK.otf` | A CID-keyed CFF (PostScript outlines) subset of Noto Sans CJK JP Regular (github.com/notofonts/noto-cjk, `Sans/OTF/Japanese/NotoSansCJKjp-Regular.otf`, SHA-256 `68a3fc98800b2a27b371f2fb79991daf3633bd89309d4ffaa6946fd587f375b5`), reduced to the characters `Ag1 .…中文字符漢字日本語你好世界、。あいうアイウ한국`, renamed "TF Test CJK". Copied unmodified from Turbo Ferret (`crates/turbo-ferret-ttf/tests/fonts`, rev `7c44927`), made there by `make-cjk-cff-subset.py` with fontTools 4.69 | `LICENSE-TFTestCJK.txt` (SIL Open Font License 1.1) |
| `TFTestEmojiCBDT.ttf` | A subset of Noto Color Emoji 2.048 (github.com/googlefonts/noto-emoji, tag `v2.048`, `fonts/NotoColorEmoji.ttf`, SHA-256 `3ed77810c203e1a67735dc19d395f32c23f2d7c0c3696690f4f78e15e57ab816`): color bitmaps (`CBDT`/`CBLC`) for U+1F600, U+2764, U+1F44D, U+1F980 and no outlines, renamed "TF Test Emoji CBDT". Copied unmodified from Turbo Ferret (same place), made there by `make-emoji-subsets.py` with fontTools 4.69 | `LICENSE-NotoColorEmoji.txt` (SIL Open Font License 1.1) |
| `TFTestEmojiSbix.ttf` | The same PNG images in an `sbix` table instead of `CBDT`/`CBLC` (a strike at 109 pixels per em for all four, one at 300 for the first, where the second is a `dupe` of it; origin offsets (-2, -10)), renamed "TF Test Emoji Sbix". Copied unmodified from Turbo Ferret (same place), made by the same script | `LICENSE-NotoColorEmoji.txt` (SIL Open Font License 1.1) |
| `TFTestEmojiCOLR.ttf` | A subset of Twemoji Mozilla 0.7.0 (github.com/mozilla/twemoji-colr, release `v0.7.0`, `Twemoji.Mozilla.ttf`, SHA-256 `6d90152ee0d29e82fe2a87793af5aa4b7ad13e6538360889e141e81ed299ee8e`, `COLR` version 0) reduced to the same four characters, renamed "TF Test Emoji COLR". Emoji art from Twemoji, Copyright Twitter, Inc and other contributors, licensed under CC-BY 4.0. Copied unmodified from Turbo Ferret (same place), made by the same script | `LICENSE-TwemojiMozilla.md` (Apache 2.0 for the font's code, CC-BY 4.0 for the art) |
| `PatterTestEmojiSeq.ttf` | A subset of Noto Color Emoji 2.048 (github.com/googlefonts/noto-emoji, tag `v2.048`, `fonts/NotoColorEmoji.ttf`, SHA-256 `3ed77810c203e1a67735dc19d395f32c23f2d7c0c3696690f4f78e15e57ab816`) keeping its `GSUB` ligatures, for the code points of flags (US, JP), a medium skin tone, the man health worker, keycap 1, heart on fire, the rainbow flag and England's tag flag, renamed "Patter Test Emoji Seq". Made by `make-emoji-seq-subset.py` with fontTools 4.69.1 | `LICENSE-NotoColorEmoji.txt` (SIL Open Font License 1.1) |

`ttc.rs` builds a `.ttc` collection from these files at test time (the fonts
inside are unmodified), so no collection is checked in.

Never give a modified DejaVu font a name containing "Bitstream" or "Vera".
