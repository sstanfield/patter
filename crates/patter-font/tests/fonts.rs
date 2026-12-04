//! Discovery on a directory of fonts, and damaged font files (`PLAN.md` 13.3).

use patter_font::discovery::FontIndex;
use patter_font::{FontConfig, FontData, Fonts, Shaped, Style};

const MONO: &[u8] = include_bytes!("../../../tests/fonts/DejaVuSansMono.ttf");
const BOLD: &[u8] = include_bytes!("../../../tests/fonts/DejaVuSansMono-Bold.ttf");
const CJK: &[u8] = include_bytes!("../../../tests/fonts/PatterTestCJK.ttf");
const CFF: &[u8] = include_bytes!("../../../tests/fonts/TFTestCJK.otf");
const EMOJI: [&[u8]; 4] = [
    include_bytes!("../../../tests/fonts/PatterTestEmojiSeq.ttf"),
    include_bytes!("../../../tests/fonts/TFTestEmojiCBDT.ttf"),
    include_bytes!("../../../tests/fonts/TFTestEmojiSbix.ttf"),
    include_bytes!("../../../tests/fonts/TFTestEmojiCOLR.ttf"),
];

include!("../../../tests/fonts/ttc.rs");

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("patter-font-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn discovery_finds_families_and_styles() {
    let dir = temp_dir("discovery");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("Mono.ttf"), MONO).unwrap();
    std::fs::write(dir.join("sub/Mono-Bold.TTF"), BOLD).unwrap();
    std::fs::write(dir.join("cjk.ttf"), CJK).unwrap();
    std::fs::write(dir.join("broken.ttf"), b"not a font").unwrap();
    std::fs::write(dir.join("readme.txt"), b"ignored").unwrap();
    let idx = FontIndex::scan(std::slice::from_ref(&dir));
    assert_eq!(idx.entries.len(), 3, "{:#?}", idx.entries);
    let regular = idx.find("dejavu sans mono", false, false).unwrap();
    assert!(regular.path.ends_with("Mono.ttf") && regular.fixed_pitch && regular.weight == 400);
    let bold = idx.find("DejaVu Sans Mono", true, false).unwrap();
    assert!(bold.path.ends_with("sub/Mono-Bold.TTF") && bold.weight == 700);
    // No italic face: the closest one (regular) is returned; synthesis happens later.
    assert!(idx.find("DejaVu Sans Mono", false, true).is_some());
    assert!(!idx.find("Patter Test CJK", false, false).unwrap().fixed_pitch);
    assert!(idx.find("No Such Family", false, false).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every face of a `.ttc` is indexed with its face number, and loads by it
/// (before T-3 only the first face was read: Menlo's bold was synthesized).
/// The index file keeps the face numbers.
#[test]
fn collections_index_every_face() {
    let dir = temp_dir("ttc");
    let fonts = dir.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("Mono.ttc"), make_ttc(&[MONO, BOLD])).unwrap();
    std::fs::write(fonts.join("Cjk.otf"), CFF).unwrap();
    let cache = dir.join("fonts.idx");
    let idx = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(idx.entries.len(), 3, "{:#?}", idx.entries);
    let bold = idx.find("DejaVu Sans Mono", true, false).unwrap();
    assert_eq!((bold.index, bold.weight, bold.style.as_str()), (1, 700, "Bold"));
    assert_eq!(idx.find("DejaVu Sans Mono", false, false).unwrap().index, 0);
    let f = FontData::load_index(&bold.path, bold.index).unwrap();
    assert_eq!((f.style(), f.index(), f.weight()), ("Bold", 1, 700));
    assert_eq!(FontData::collection_len(f.file_bytes()), 2);
    // A CFF font is listed and usable (it used to be marked unusable).
    let cff = idx.find("TF Test CJK", false, false).unwrap();
    assert!(cff.outlines && !cff.color);
    // Read back from the index file once the scan's second has passed.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let a = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    let b = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(a, b, "read back from the cache");
    assert_eq!(b.entries, idx.entries);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Overlapping roots (macOS lists `/System/Library/Fonts` and its
/// `Supplemental` subdirectory) and symlinked directories index each font once.
#[test]
fn overlapping_roots_and_links_index_each_font_once() {
    let dir = temp_dir("overlap");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("Mono.ttf"), MONO).unwrap();
    std::fs::write(dir.join("sub/Mono-Bold.ttf"), BOLD).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("sub"), dir.join("link")).unwrap();
    let idx = FontIndex::scan(&[dir.clone(), dir.join("sub"), dir.clone()]);
    let mut paths: Vec<_> = idx.entries.iter().map(|e| e.path.clone()).collect();
    paths.sort();
    assert_eq!(paths, [dir.join("Mono.ttf"), dir.join("sub/Mono-Bold.ttf")]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unrepresentable_paths_disable_the_index_file_but_not_discovery() {
    let dir = temp_dir("tabs");
    let fonts = dir.join("with\ttab");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("Mono.ttf"), MONO).unwrap();
    let cache = dir.join("fonts.idx");
    let idx = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(idx.entries.len(), 1);
    assert!(!cache.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn discovery_index_is_cached_and_rebuilt_when_a_directory_changes() {
    let dir = temp_dir("cache");
    let cache = dir.join("cache/fonts.idx");
    let fonts = dir.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("Mono.ttf"), MONO).unwrap();
    FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert!(cache.exists());
    // Read back from the cache once the scan's second has passed.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let a = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    let b = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(a, b, "read back from the cache");
    // A font added in the same second as the scan is still found: an index
    // is not trusted for directories changed in the second it was made.
    std::fs::write(fonts.join("Bold.ttf"), BOLD).unwrap();
    let c = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(c.entries.len(), 2);
    // Fewer directories asked for: their fonts are gone.
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("Cjk.ttf"), CJK).unwrap();
    let both = FontIndex::load_or_scan(&[fonts.clone(), other.clone()], Some(&cache));
    assert_eq!(both.entries.len(), 3);
    let one = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert_eq!(one.entries.len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An index written by an older patter is scanned again, not read: index
/// 4's names could be in another language than English (Al Tarikh in
/// Arabic, before Turbo Ferret's deviation 77).
#[test]
fn an_index_of_an_older_format_is_scanned_again() {
    let dir = temp_dir("format");
    let cache = dir.join("fonts.idx");
    let fonts = dir.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("Mono.ttf"), MONO).unwrap();
    FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    // Scanned again once the directory's second has passed: an index that
    // is read back from now on.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    let text = std::fs::read_to_string(&cache).unwrap();
    let (first, rest) = text.split_once('\n').unwrap();
    assert!(first.starts_with("patter-fonts "), "{first}");
    // The same index as format 4 would have it, with a name scanning never gives.
    std::fs::write(&cache, format!("patter-fonts 4\n{}", rest.replace("DejaVu Sans Mono", "Old Name"))).unwrap();
    let idx = FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache));
    assert!(idx.find("DejaVu Sans Mono", false, false).is_some(), "{:#?}", idx.entries);
    assert!(idx.find("Old Name", false, false).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A font directory that did not exist at the first scan is noticed once it
/// is created (`~/.local/share/fonts` made later; the index once stayed
/// "fresh" for ever).
#[test]
fn a_font_directory_created_later_is_noticed() {
    let dir = temp_dir("later");
    let cache = dir.join("fonts.idx");
    let fonts = dir.join("not-yet");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache)).entries.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache)).entries.is_empty());
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("Mono.ttf"), MONO).unwrap();
    assert_eq!(FontIndex::load_or_scan(std::slice::from_ref(&fonts), Some(&cache)).entries.len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn damage(r: &mut Rng, src: &[u8]) -> Vec<u8> {
    let mut d = src.to_vec();
    match r.below(4) {
        0 => d.truncate(r.below(d.len())),
        1 => {
            // Corrupt the table directory or the head of a table.
            for _ in 0..1 + r.below(8) {
                let i = r.below(400.min(d.len()));
                d[i] = r.next() as u8;
            }
        }
        _ => {
            for _ in 0..1 + r.below(64) {
                let i = r.below(d.len());
                d[i] = r.next() as u8;
            }
        }
    }
    d
}

fn exercise(bytes: Vec<u8>) {
    let Ok(font) = FontData::parse(bytes) else { return };
    let mut cfg = FontConfig::new(font.clone(), 14.0);
    cfg.fallback.push(font.into());
    let mut fonts = Fonts::new(cfg);
    let m = fonts.metrics();
    assert!(m.width >= 1 && m.height >= 1 && m.baseline < m.height);
    for c in ['A', 'g', '0', '中', '─', 'é', '\u{FFFD}', '\u{1F600}', '\u{1F980}'] {
        for style in [Style::Regular, Style::BoldItalic] {
            let _ = fonts.glyph_char(c, style, 1);
        }
    }
    let _ = fonts.glyph_cluster("e\u{301}", Style::Regular, 1);
    for seq in [
        "\u{2764}\u{FE0F}",
        "\u{1F1FA}\u{1F1F8}",
        "\u{1F44D}\u{1F3FD}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F468}\u{200D}\u{2695}\u{FE0F}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
    ] {
        let _ = fonts.glyph_cluster(seq, Style::Regular, 2);
    }
    let _ = shape_words(&mut fonts);
    let _ = fonts.take_atlas_updates();
}

/// Words with ligatures in the fonts that have them, shaped, and whatever
/// glyphs come out drawn; how many words changed.
fn shape_words(fonts: &mut Fonts) -> usize {
    let mut out = Vec::new();
    let mut changed = 0;
    for word in ["->", "!==", "<!--", "www", "a::b", "|||>", "=====", "x->y!=z", "...", "fi"] {
        let chars: Vec<char> = word.chars().collect();
        for (before, after) in [(false, false), (true, true)] {
            for style in [Style::Regular, Style::Bold] {
                if fonts.ligatures(&chars, style, before, after, &mut out) {
                    changed += 1;
                    assert_eq!(out.len(), chars.len());
                    for s in out.clone() {
                        if let Shaped::Glyph(g) = s {
                            let _ = fonts.glyph_id(g, style);
                        }
                    }
                }
            }
        }
    }
    changed
}

/// The offset and length of table `tag` in a font file.
fn table_range(d: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let be32 = |o: usize| u32::from_be_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    (0..n).map(|i| 12 + 16 * i).find(|&rec| &d[rec..rec + 4] == tag).map(|rec| (be32(rec + 8), be32(rec + 12)))
}

/// Ligature tables (`GSUB`, `GDEF`) damaged where they are: offsets that
/// point anywhere, counts that do not fit, lookups that call themselves.
/// Shaping must neither panic nor run on (each word's work is bounded).
#[test]
fn damaged_ligature_tables_never_panic() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts");
    let files = [
        "FiraCode/FiraCode-Regular.ttf",
        "JetBrainsMono/JetBrainsMono-Regular.ttf",
        "CascadiaCode/CascadiaCode-Regular.ttf",
        "MonaspaceNeon/MonaspaceNeon-Regular.otf",
    ];
    let fonts: Vec<Vec<u8>> = files.iter().map(|f| std::fs::read(dir.join(f)).unwrap()).collect();
    let iterations = std::env::var("FONT_FUZZ_ITER").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let mut r = Rng(0x5eed_1a7e_c0de_0f0f);
    let start = std::time::Instant::now();
    let (mut shaped, mut tried) = (0, 0);
    for i in 0..iterations {
        let mut d = fonts[i % fonts.len()].clone();
        let tag = if r.below(4) == 0 { b"GDEF" } else { b"GSUB" };
        let Some((off, len)) = table_range(&d, tag) else { continue };
        // Near the start (headers, lists, the first lookups) or anywhere.
        let span = if r.below(2) == 0 { len.min(2048) } else { len };
        for _ in 0..1 + r.below(16) {
            let k = off + r.below(span.max(1));
            if k < d.len() {
                d[k] = r.next() as u8;
            }
        }
        let Ok(font) = FontData::parse(d) else { continue };
        let mut f = Fonts::new(FontConfig::new(font, 14.0));
        tried += 1;
        shaped += usize::from(shape_words(&mut f) > 0);
    }
    // The damage leaves most fonts shaping (else this tests only the
    // first checks).
    assert!(shaped * 2 > tried, "{shaped} of {tried} damaged fonts still had ligatures");
    eprintln!("{shaped} of {tried} damaged fonts still had ligatures");
    // Bounded work: debug builds included, well under a second a font.
    assert!(start.elapsed().as_secs_f64() < iterations as f64 * 1.0, "{:?}", start.elapsed());
}

#[test]
fn damaged_fonts_never_panic() {
    let iterations = std::env::var("FONT_FUZZ_ITER").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut r = Rng(0x1234_5678_9abc_def1);
    for i in 0..iterations {
        let src = [CJK, MONO, CFF, EMOJI[0], EMOJI[1], EMOJI[2], EMOJI[3], EMOJI[0]][i % 8];
        exercise(damage(&mut r, src));
    }
}

/// Found by cargo-fuzz: a font whose cell is too small for an underline below
/// the baseline made the metrics code panic (`clamp` with min > max).
#[test]
fn fuzz_regression_tiny_cell() {
    exercise(include_bytes!("data/fuzz-tiny-cell.ttf").to_vec());
}

/// A FIFO named like a font in a font directory does not hang the scan
/// (which runs on the main thread): only regular files are read. Reading
/// it blocked until someone wrote to it: for ever.
#[cfg(unix)]
#[test]
fn a_fifo_in_a_font_directory_does_not_hang_the_scan() {
    use std::time::Duration;
    let dir = temp_dir("fifo");
    let fifo = dir.join("pipe.ttf");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let (tx, rx) = std::sync::mpsc::channel();
    let d = dir.clone();
    std::thread::spawn(move || {
        let _ = tx.send(FontIndex::scan(&[d]).entries.len());
    });
    let done = rx.recv_timeout(Duration::from_secs(3));
    // Let a scan that did block go on: a writer opening the FIFO ends its
    // read (on a thread: with no reader the open itself blocks).
    let f = fifo.clone();
    std::thread::spawn(move || drop(std::fs::OpenOptions::new().write(true).open(f)));
    let _ = rx.recv_timeout(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(done, Ok(0), "the scan was still reading the FIFO after 3 s");
}
