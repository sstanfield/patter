# Test fonts

Fonts used by the font and rendering tests (golden images). Each has its
licence next to it.

| File | What | Licence |
|---|---|---|
| `DejaVuSansMono.ttf`, `DejaVuSansMono-Bold.ttf` | DejaVu Sans Mono 2.37, unmodified, from `dejavu-fonts-ttf-2.37.tar.bz2` (github.com/dejavu-fonts/dejavu-fonts, release `version_2_37`, SHA-256 `fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7`) | `LICENSE-DejaVu.txt` (Bitstream Vera licence plus public-domain changes) |
| `PatterTestCJK.ttf` | A subset of Noto Sans SC (github.com/google/fonts, `ofl/notosanssc/NotoSansSC[wght].ttf`), instanced at weight 400, reduced to the characters `中文字符漢字日本語你好世界、。`, renamed "Patter Test CJK" (the OFL forbids reserved names in modified fonts). Made by `make-cjk-subset.py` with fontTools | `LICENSE-PatterTestCJK.txt` (SIL Open Font License 1.1) |

Never give a modified DejaVu font a name containing "Bitstream" or "Vera".
