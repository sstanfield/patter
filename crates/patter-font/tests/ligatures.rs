//! Ligatures (D-149) against HarfBuzz: `tests/data/ligatures.txt`, made by
//! `make-ligatures.py` from the fonts in `fonts/`, says what each cell of a
//! word draws with the font's `calt`, `liga` and `clig`. patter's shaper
//! must say the same, cell for cell.

use std::collections::HashMap;
use std::path::PathBuf;

use patter_font::{FontConfig, FontData, Fonts, Shaped, Style};

fn font_file(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fonts").join(path)
}

#[test]
fn every_word_is_shaped_as_harfbuzz_shapes_it() {
    let data = include_str!("data/ligatures.txt");
    let mut stacks: HashMap<&str, Fonts> = HashMap::new();
    let (mut checked, mut changed, mut wrong) = (0, 0, Vec::new());
    let mut out = Vec::new();
    for line in data.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let [path, ctx, word, want] = f[..] else { panic!("bad line {line:?}") };
        let fonts = stacks
            .entry(path)
            .or_insert_with(|| Fonts::new(FontConfig::new(FontData::load(font_file(path)).unwrap(), 16.0)));
        let chars: Vec<char> = word.chars().collect();
        assert!(chars.iter().all(|&c| fonts.ligature_char(c, Style::Regular)), "{path}: {word}");
        let ctx = ctx == "ctx";
        let any = fonts.ligatures(&chars, Style::Regular, ctx, ctx, &mut out);
        let got: Vec<String> = if any {
            out.iter()
                .map(|s| match s {
                    Shaped::Same => "=".to_string(),
                    Shaped::Nothing => "-".to_string(),
                    Shaped::Glyph(g) => g.to_string(),
                })
                .collect()
        } else {
            vec!["=".to_string(); chars.len()]
        };
        let want: Vec<String> =
            if want == "x" { vec!["=".to_string(); chars.len()] } else { want.split(' ').map(String::from).collect() };
        checked += 1;
        changed += usize::from(want.iter().any(|w| w != "="));
        if got != want {
            wrong.push(format!("{path} {word:?} (ctx {ctx}): want {want:?}, got {got:?}"));
        }
    }
    assert!(checked > 1000 && changed > 500, "{checked} words, {changed} with ligatures");
    assert!(wrong.is_empty(), "{} of {checked} differ:\n{}", wrong.len(), wrong[..wrong.len().min(30)].join("\n"));
}

/// A font without ligature features changes nothing; nor does a word of
/// characters it has no rules for.
#[test]
fn fonts_without_ligatures_and_plain_words() {
    let mut out = Vec::new();
    let mut hack = Fonts::new(FontConfig::new(FontData::load(font_file("Hack/Hack-Regular.ttf")).unwrap(), 16.0));
    assert!(!hack.ligatures(&['-', '>'], Style::Regular, false, false, &mut out));
    let mut fira =
        Fonts::new(FontConfig::new(FontData::load(font_file("FiraCode/FiraCode-Regular.ttf")).unwrap(), 16.0));
    assert!(fira.ligatures(&['-', '>'], Style::Regular, false, false, &mut out));
    assert!(!fira.ligatures(&['a', 'b', 'c'], Style::Regular, false, false, &mut out));
    // A blank, box drawing and a character the face lacks take no part.
    assert!(!fira.ligature_char(' ', Style::Regular));
    assert!(!fira.ligature_char('─', Style::Regular));
    assert!(!fira.ligature_char('中', Style::Regular));
    // The piece is a glyph like any other, with room left of its cell.
    let Shaped::Glyph(g) = out_of(&mut fira, "->")[1] else { panic!() };
    let slot = fira.glyph_id(g, Style::Regular).unwrap();
    assert!(slot.left < 0, "the arrow's head draws back over the hyphen's cell: {slot:?}");
}

fn out_of(f: &mut Fonts, word: &str) -> Vec<Shaped> {
    let mut out = Vec::new();
    let chars: Vec<char> = word.chars().collect();
    assert!(f.ligatures(&chars, Style::Regular, false, false, &mut out));
    out
}
