//! The official UAX #29 conformance test (`GraphemeBreakTest.txt`, copied here
//! by `tools/ucdgen`) must pass completely.

use patter_unicode::GraphemeSegmenter;

#[test]
fn grapheme_break_test_passes_completely() {
    let data = include_str!("data/GraphemeBreakTest.txt");
    let mut cases = 0;
    let mut failures = Vec::new();
    for line in data.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        // "÷ 0020 × 0308 ÷ 0020 ÷": a code point is preceded by its break mark.
        let mut expected = Vec::new();
        let mut cps = Vec::new();
        let mut mark = None;
        for tok in line.split_whitespace() {
            match tok {
                "÷" => mark = Some(true),
                "×" => mark = Some(false),
                hex => {
                    cps.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap());
                    expected.push(mark.take().unwrap());
                }
            }
        }
        let mut seg = GraphemeSegmenter::new();
        let got: Vec<bool> = cps.iter().map(|c| seg.feed(*c)).collect();
        cases += 1;
        if got != expected {
            failures.push(format!("{line}\n  got {got:?}"));
        }
    }
    assert!(cases > 700, "test data looks truncated ({cases} cases)");
    assert!(failures.is_empty(), "{} of {cases} cases failed:\n{}", failures.len(), failures.join("\n"));
}

/// Cross-check against `unicode-segmentation` on sequences the official test
/// does not cover: every pair of a set of interesting code points.
#[test]
fn matches_unicode_segmentation_on_pairs_and_triples() {
    use unicode_segmentation::UnicodeSegmentation;
    let sample: Vec<char> = [
        'a',
        ' ',
        '\r',
        '\n',
        '\u{1}',
        '\u{0301}',
        '\u{200D}',
        '\u{FE0F}',
        '\u{1F1E6}',
        '\u{1F1E8}',
        '\u{0600}',
        '\u{0903}',
        '\u{1100}',
        '\u{1161}',
        '\u{11A8}',
        '\u{AC00}',
        '\u{AC01}',
        '😀',
        '\u{1F3FB}',
        '\u{0915}',
        '\u{094D}',
        '\u{0924}',
        '\u{00A9}',
        '\u{E0061}',
    ]
    .to_vec();
    let mut checked = 0;
    for &a in &sample {
        for &b in &sample {
            for &c in &sample {
                let s: String = [a, b, c].iter().collect();
                let want: Vec<usize> = s.grapheme_indices(true).map(|(i, _)| i).collect();
                let mut seg = GraphemeSegmenter::new();
                let got: Vec<usize> = s.char_indices().filter(|(_, ch)| seg.feed(*ch)).map(|(i, _)| i).collect();
                assert_eq!(got, want, "{:?}", [a, b, c]);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, sample.len().pow(3));
}
