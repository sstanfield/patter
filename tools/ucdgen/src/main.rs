//! `ucdgen`: generates `crates/patter-unicode/src/tables.rs` from the Unicode
//! Character Database, and copies `GraphemeBreakTest.txt` next to the tests.
//!
//! ```text
//! cargo run -p patter-ucdgen -- --fetch          # download (curl), verify, generate
//! cargo run -p patter-ucdgen -- --ucd DIR        # use files already in DIR
//! cargo run -p patter-ucdgen -- --check          # exit 1 if the checked-in files are stale
//! ```
//!
//! The UCD files are downloaded into `target/ucd/<version>/` and are not
//! checked in. Each is verified against the SHA-256 recorded in [`FILES`]. To
//! move to a new Unicode version, change [`VERSION`], run with `--fetch
//! --update-hashes`, review the diff of `tables.rs`, run the tests, and record
//! the change in `design/decisions.md`.
//!
//! The rules that turn properties into widths are in [`width_class`]; they
//! follow `wcwidth` as glibc, musl and the `unicode-width` crate apply it for
//! terminals (see `PLAN.md` section 7).

mod sha256;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The pinned Unicode version.
const VERSION: (u8, u8, u8) = (17, 0, 0);

const BASE_URL: &str = "https://www.unicode.org/Public";

/// The input files (path below `ucd/`) and their SHA-256.
const FILES: &[(&str, &str)] = &[
    ("UnicodeData.txt", "2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c"),
    ("EastAsianWidth.txt", "ea7ce50f3444a050333448dffef1cadd9325af55cbb764b4a2280faf52170a33"),
    ("DerivedCoreProperties.txt", "24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08"),
    ("PropList.txt", "130dcddcaadaf071008bdfce1e7743e04fdfbc910886f017d9f9ac931d8c64dd"),
    ("emoji/emoji-data.txt", "2cb2bb9455cda83e8481541ecf5b6dfda66a3bb89efa3fa7c5297eccf607b72b"),
    ("auxiliary/GraphemeBreakProperty.txt", "d6b51d1d2ae5c33b451b7ed994b48f1f4dc62b2272a5831e7fd418514a6bae89"),
    ("auxiliary/GraphemeBreakTest.txt", "e2d134d2c52919bace503ebb6a551c1855fe1a1faec18478c78fff254a1793ec"),
];

const NUM_CP: usize = 0x11_0000;

// Packed property layout; must match `crates/patter-unicode/src/lib.rs`.
const WIDTH_ZERO: u16 = 0;
const WIDTH_NARROW: u16 = 1;
const WIDTH_WIDE: u16 = 2;
const WIDTH_AMBIGUOUS: u16 = 3;
const GCB_SHIFT: u16 = 2;
const EXT_PICT: u16 = 1 << 6;
const EMOJI: u16 = 1 << 7;
const EMOJI_PRESENTATION: u16 = 1 << 8;
const INCB_SHIFT: u16 = 9;
const EMOJI_MODIFIER_BASE: u16 = 1 << 11;

/// Grapheme_Cluster_Break values in the order of `patter_unicode::GraphemeBreak`.
const GCB_NAMES: &[&str] = &[
    "Other",
    "CR",
    "LF",
    "Control",
    "Extend",
    "ZWJ",
    "Regional_Indicator",
    "Prepend",
    "SpacingMark",
    "L",
    "V",
    "T",
    "LV",
    "LVT",
];
const GCB_LV: u16 = 12;
const GCB_LVT: u16 = 13;
const GCB_V: u16 = 10;
const GCB_T: u16 = 11;
const GCB_PREPEND: u16 = 7;
const GCB_RI: u16 = 6;

/// InCB values in the order of `patter_unicode::Incb` (0 is None).
const INCB_NAMES: &[&str] = &["None", "Linker", "Consonant", "Extend"];

struct Args {
    ucd: Option<PathBuf>,
    fetch: bool,
    check: bool,
    update_hashes: bool,
}

fn main() -> ExitCode {
    let mut args = Args { ucd: None, fetch: false, check: false, update_hashes: false };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--ucd" => args.ucd = it.next().map(PathBuf::from),
            "--fetch" => args.fetch = true,
            "--check" => args.check = true,
            "--update-hashes" => args.update_hashes = true,
            "-h" | "--help" => {
                println!("usage: ucdgen [--ucd DIR] [--fetch] [--update-hashes] [--check]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("ucdgen: unknown argument {other:?}");
                return ExitCode::from(2);
            }
        }
    }
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("ucdgen: {e}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    // tools/ucdgen -> workspace root
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).expect("workspace root").to_path_buf()
}

fn run(args: &Args) -> Result<ExitCode, String> {
    let root = workspace_root();
    let (ma, mi, pa) = VERSION;
    let ucd = args.ucd.clone().unwrap_or_else(|| root.join(format!("target/ucd/{ma}.{mi}.{pa}")));
    let mut ok = true;
    for (name, hash) in FILES {
        let path = ucd.join(name);
        if !path.exists() {
            if !args.fetch {
                return Err(format!("{} is missing; run with --fetch", path.display()));
            }
            fetch(name, &path)?;
        }
        let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let got = sha256::hex_digest(&data);
        if got != *hash {
            if args.update_hashes {
                println!("(\"{name}\", \"{got}\"),");
            } else {
                eprintln!("{}: SHA-256 {got}, expected {hash}", path.display());
            }
            ok = false;
        }
    }
    if !ok {
        if args.update_hashes {
            println!("update FILES in tools/ucdgen/src/main.rs with the lines above, then run again");
        }
        return Err("hash mismatch".into());
    }

    let tables = generate(&ucd)?;
    let test_data = std::fs::read(ucd.join("auxiliary/GraphemeBreakTest.txt")).map_err(|e| e.to_string())?;

    let out_tables = root.join("crates/patter-unicode/src/tables.rs");
    let out_test = root.join("crates/patter-unicode/tests/data/GraphemeBreakTest.txt");
    if args.check {
        let cur_tables = std::fs::read_to_string(&out_tables).unwrap_or_default();
        let cur_test = std::fs::read(&out_test).unwrap_or_default();
        if cur_tables != tables || cur_test != test_data {
            eprintln!("ucdgen: checked-in tables are stale; run `cargo run -p patter-ucdgen`");
            return Ok(ExitCode::FAILURE);
        }
        println!("ucdgen: tables are current");
        return Ok(ExitCode::SUCCESS);
    }
    std::fs::write(&out_tables, &tables).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_test.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&out_test, &test_data).map_err(|e| e.to_string())?;
    println!("ucdgen: wrote {} and {}", out_tables.display(), out_test.display());
    Ok(ExitCode::SUCCESS)
}

fn fetch(name: &str, path: &Path) -> Result<(), String> {
    let (ma, mi, pa) = VERSION;
    let url = format!("{BASE_URL}/{ma}.{mi}.{pa}/ucd/{name}");
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    eprintln!("fetching {url}");
    let status = Command::new("curl")
        .args(["-sSfL", "-o"])
        .arg(path)
        .arg(&url)
        .status()
        .map_err(|e| format!("running curl: {e}"))?;
    if !status.success() {
        return Err(format!("curl failed for {url}"));
    }
    Ok(())
}

/// One data line of a UCD property file: a code point range and the fields
/// after it (comments stripped, whitespace trimmed).
struct Line<'a> {
    lo: u32,
    hi: u32,
    fields: Vec<&'a str>,
}

fn parse_lines(text: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split(';').map(str::trim);
        let range = parts.next().unwrap();
        let (lo, hi) = match range.split_once("..") {
            Some((a, b)) => (u32::from_str_radix(a, 16).unwrap(), u32::from_str_radix(b, 16).unwrap()),
            None => {
                let v = u32::from_str_radix(range, 16).unwrap();
                (v, v)
            }
        };
        out.push(Line { lo, hi, fields: parts.collect() });
    }
    out
}

fn read(ucd: &Path, name: &str) -> Result<String, String> {
    std::fs::read_to_string(ucd.join(name)).map_err(|e| format!("{name}: {e}"))
}

/// Sets `flags[cp] = true` for every code point whose first field is `prop`.
fn load_flag(text: &str, prop: &str, flags: &mut [bool]) {
    for l in parse_lines(text) {
        if l.fields.first() == Some(&prop) {
            for cp in l.lo..=l.hi {
                flags[cp as usize] = true;
            }
        }
    }
}

struct Props {
    cc: Vec<bool>,
    eaw: Vec<u8>, // 0 N/Na/H, 1 W/F, 2 A
    dicp: Vec<bool>,
    gr_ext: Vec<bool>,
    pcm: Vec<bool>,
    ext_pict: Vec<bool>,
    emoji: Vec<bool>,
    emoji_pres: Vec<bool>,
    emoji_mod_base: Vec<bool>,
    gcb: Vec<u16>,
    incb: Vec<u16>,
}

fn load(ucd: &Path) -> Result<Props, String> {
    let mut p = Props {
        cc: vec![false; NUM_CP],
        eaw: vec![0; NUM_CP],
        dicp: vec![false; NUM_CP],
        gr_ext: vec![false; NUM_CP],
        pcm: vec![false; NUM_CP],
        ext_pict: vec![false; NUM_CP],
        emoji: vec![false; NUM_CP],
        emoji_pres: vec![false; NUM_CP],
        emoji_mod_base: vec![false; NUM_CP],
        gcb: vec![0; NUM_CP],
        incb: vec![0; NUM_CP],
    };

    // UnicodeData.txt: field 2 is the general category; ranges are given as
    // "<..., First>" / "<..., Last>" pairs, but Cc never uses them.
    for line in read(ucd, "UnicodeData.txt")?.lines() {
        let f: Vec<&str> = line.split(';').collect();
        if f.len() > 2 && f[2] == "Cc" {
            p.cc[u32::from_str_radix(f[0], 16).unwrap() as usize] = true;
        }
    }

    for l in parse_lines(&read(ucd, "EastAsianWidth.txt")?) {
        let v = match l.fields[0] {
            "W" | "F" => 1,
            "A" => 2,
            "N" | "Na" | "H" => 0,
            other => return Err(format!("EastAsianWidth: unknown value {other}")),
        };
        for cp in l.lo..=l.hi {
            p.eaw[cp as usize] = v;
        }
    }

    let dcp = read(ucd, "DerivedCoreProperties.txt")?;
    load_flag(&dcp, "Default_Ignorable_Code_Point", &mut p.dicp);
    load_flag(&dcp, "Grapheme_Extend", &mut p.gr_ext);
    for l in parse_lines(&dcp) {
        if l.fields.first() == Some(&"InCB") {
            let v = INCB_NAMES.iter().position(|n| *n == l.fields[1]).ok_or("InCB: unknown value")? as u16;
            for cp in l.lo..=l.hi {
                p.incb[cp as usize] = v;
            }
        }
    }

    load_flag(&read(ucd, "PropList.txt")?, "Prepended_Concatenation_Mark", &mut p.pcm);

    let emoji = read(ucd, "emoji/emoji-data.txt")?;
    load_flag(&emoji, "Extended_Pictographic", &mut p.ext_pict);
    load_flag(&emoji, "Emoji", &mut p.emoji);
    load_flag(&emoji, "Emoji_Presentation", &mut p.emoji_pres);
    load_flag(&emoji, "Emoji_Modifier_Base", &mut p.emoji_mod_base);

    for l in parse_lines(&read(ucd, "auxiliary/GraphemeBreakProperty.txt")?) {
        let v = GCB_NAMES.iter().position(|n| *n == l.fields[0]).ok_or("GCB: unknown value")? as u16;
        for cp in l.lo..=l.hi {
            p.gcb[cp as usize] = v;
        }
    }
    Ok(p)
}

fn is_hangul_jamo(cp: usize) -> bool {
    (0x1160..=0x11FF).contains(&cp) || (0xD7B0..=0xD7FF).contains(&cp)
}

/// The terminal width class of one code point.
///
/// Zero: controls (Cc), Default_Ignorable_Code_Point, Grapheme_Extend
/// (Mn, Me and a few Mc), Hangul medial and final jamo, and Prepend characters
/// that are not Prepended_Concatenation_Marks (plus a few PCMs that are
/// invisible). Then wide: East Asian Wide/Fullwidth, or Emoji_Presentation
/// (except regional indicators, which are narrow alone, like `wcwidth`).
/// Ambiguous: East Asian Ambiguous. Everything else is narrow.
fn width_class(p: &Props, cp: usize) -> u16 {
    // Exceptions to the zero rules, as in `unicode-width`:
    // U+00AD SOFT HYPHEN is visible in a terminal (st, xterm print it narrow).
    // U+115F HANGUL CHOSEONG FILLER combines with vowel jamo into a wide syllable.
    // U+2D7F TIFINAGH CONSONANT JOINER is visible on its own.
    if cp == 0xAD {
        return WIDTH_NARROW;
    }
    if cp == 0x115F {
        return WIDTH_WIDE;
    }
    let mut zero = p.cc[cp] || p.dicp[cp] || p.gr_ext[cp];
    zero |= is_hangul_jamo(cp) && (p.gcb[cp] == GCB_V || p.gcb[cp] == GCB_T);
    zero |= p.gcb[cp] == GCB_PREPEND && !p.pcm[cp];
    // Invisible Prepended_Concatenation_Marks, and DEVANAGARI CARET.
    zero |= matches!(cp, 0x070F | 0x0605 | 0x0890 | 0x0891 | 0x08E2 | 0xA8FA);
    if cp == 0x2D7F {
        zero = false;
    }
    if zero {
        WIDTH_ZERO
    } else if p.gcb[cp] == GCB_RI {
        WIDTH_NARROW
    } else if p.eaw[cp] == 1 || p.emoji_pres[cp] {
        WIDTH_WIDE
    } else if p.eaw[cp] == 2 {
        WIDTH_AMBIGUOUS
    } else {
        WIDTH_NARROW
    }
}

fn generate(ucd: &Path) -> Result<String, String> {
    let p = load(ucd)?;

    // Hangul syllables: the table stores LV for the whole block and the lookup
    // derives LVT arithmetically. Verify the data agrees with that.
    for (cp, &gcb) in p.gcb.iter().enumerate().take(0xD7A3 + 1).skip(0xAC00) {
        let expect = if (cp - 0xAC00).is_multiple_of(28) { GCB_LV } else { GCB_LVT };
        if gcb != expect {
            return Err(format!("Hangul syllable U+{cp:04X} has unexpected GCB {gcb}"));
        }
    }

    let mut packed = vec![0u16; NUM_CP];
    for (cp, v) in packed.iter_mut().enumerate() {
        let mut gcb = p.gcb[cp];
        if gcb == GCB_LVT && (0xAC00..=0xD7A3).contains(&cp) {
            gcb = GCB_LV;
        }
        *v = width_class(&p, cp)
            | (gcb << GCB_SHIFT)
            | if p.ext_pict[cp] { EXT_PICT } else { 0 }
            | if p.emoji[cp] { EMOJI } else { 0 }
            | if p.emoji_pres[cp] { EMOJI_PRESENTATION } else { 0 }
            | if p.emoji_mod_base[cp] { EMOJI_MODIFIER_BASE } else { 0 }
            | (p.incb[cp] << INCB_SHIFT);
    }

    // Distinct property combinations; each code point stores a small index.
    let mut combos: Vec<u16> = Vec::new();
    let mut combo_of: HashMap<u16, u8> = HashMap::new();
    let mut idx = vec![0u8; NUM_CP];
    for (cp, v) in packed.iter().enumerate() {
        let next = combos.len();
        let i = *combo_of.entry(*v).or_insert_with(|| {
            combos.push(*v);
            next as u8
        });
        if combos.len() > 256 {
            return Err("more than 256 distinct property combinations".into());
        }
        idx[cp] = i;
    }

    // Three-level table; try a range of block sizes and keep the smallest.
    let mut best: Option<Layout> = None;
    for leaf_bits in 3..=8 {
        for mid_bits in 2..=8 {
            if leaf_bits + mid_bits > 16 {
                continue;
            }
            let l = Layout::build(&idx, leaf_bits, mid_bits);
            if best.as_ref().is_none_or(|b| l.size() < b.size()) {
                best = Some(l);
            }
        }
    }
    let l = best.unwrap();

    // Self-check: the layout reproduces every code point.
    for (cp, want) in idx.iter().enumerate() {
        assert_eq!(l.get(cp), *want);
    }

    let (ma, mi, pa) = VERSION;
    let mut s = String::new();
    writeln!(s, "// Generated by `tools/ucdgen` from the Unicode Character Database {ma}.{mi}.{pa}.").unwrap();
    writeln!(s, "// Do not edit: run `cargo run -p patter-ucdgen -- --fetch` instead.").unwrap();
    writeln!(s, "//").unwrap();
    writeln!(s, "// Data derived from the UCD, Copyright (c) Unicode, Inc., under the Unicode License v3").unwrap();
    writeln!(s, "// (see crates/patter-unicode/LICENSE-UNICODE).").unwrap();
    writeln!(s, "//").unwrap();
    writeln!(
        s,
        "// Total size: {} bytes ({} combinations, root {}, mid {}x{}, leaves {}x{}).",
        l.size() + combos.len() * 2,
        combos.len(),
        l.root.len(),
        l.mids_count(),
        1 << l.mid_bits,
        l.leaves_count(),
        1 << l.leaf_bits
    )
    .unwrap();
    writeln!(s).unwrap();
    writeln!(s, "/// The Unicode version of these tables.").unwrap();
    writeln!(s, "pub const UNICODE_VERSION: (u8, u8, u8) = ({ma}, {mi}, {pa});").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "pub(crate) const LEAF_BITS: u32 = {};", l.leaf_bits).unwrap();
    writeln!(s, "pub(crate) const MID_BITS: u32 = {};", l.mid_bits).unwrap();
    writeln!(s).unwrap();
    emit(&mut s, "PROPS", "u16", &combos.iter().map(|v| *v as u32).collect::<Vec<_>>());
    emit(&mut s, "ROOT", l.root_type(), &l.root);
    emit(&mut s, "MID", l.mid_type(), &l.mid);
    emit(&mut s, "LEAF", "u8", &l.leaf.iter().map(|v| *v as u32).collect::<Vec<_>>());
    Ok(s)
}

fn emit(s: &mut String, name: &str, ty: &str, vals: &[u32]) {
    writeln!(s, "pub(crate) static {name}: [{ty}; {}] = [", vals.len()).unwrap();
    let hex = ty == "u16" && name == "PROPS";
    let mut line = String::from("   ");
    for v in vals {
        let item = if hex { format!(" 0x{v:04x},") } else { format!(" {v},") };
        if line.len() + item.len() > 118 {
            writeln!(s, "{line}").unwrap();
            line = String::from("   ");
        }
        line.push_str(&item);
    }
    if line.len() > 3 {
        writeln!(s, "{line}").unwrap();
    }
    writeln!(s, "];").unwrap();
    writeln!(s).unwrap();
}

/// A three-level lookup: `ROOT[cp >> (mid+leaf)]` selects a mid block,
/// whose entry for `(cp >> leaf) & mask` selects a leaf block, whose entry for
/// `cp & mask` is the combination index.
struct Layout {
    leaf_bits: u32,
    mid_bits: u32,
    root: Vec<u32>,
    mid: Vec<u32>,
    leaf: Vec<u8>,
}

impl Layout {
    fn build(idx: &[u8], leaf_bits: u32, mid_bits: u32) -> Layout {
        let leaf_len = 1usize << leaf_bits;
        let mid_len = 1usize << mid_bits;
        let mut leaves: Vec<&[u8]> = Vec::new();
        let mut leaf_ids: HashMap<&[u8], u32> = HashMap::new();
        let mut leaf_index = Vec::new();
        for chunk in idx.chunks(leaf_len) {
            let id = *leaf_ids.entry(chunk).or_insert_with(|| {
                leaves.push(chunk);
                (leaves.len() - 1) as u32
            });
            leaf_index.push(id);
        }
        let mut mids: Vec<&[u32]> = Vec::new();
        let mut mid_ids: HashMap<&[u32], u32> = HashMap::new();
        let mut root = Vec::new();
        for chunk in leaf_index.chunks(mid_len) {
            let id = *mid_ids.entry(chunk).or_insert_with(|| {
                mids.push(chunk);
                (mids.len() - 1) as u32
            });
            root.push(id);
        }
        Layout { leaf_bits, mid_bits, root, mid: mids.concat(), leaf: leaves.concat() }
    }

    fn mids_count(&self) -> usize {
        self.mid.len() >> self.mid_bits
    }

    fn leaves_count(&self) -> usize {
        self.leaf.len() >> self.leaf_bits
    }

    fn root_type(&self) -> &'static str {
        if self.mids_count() <= 256 { "u8" } else { "u16" }
    }

    fn mid_type(&self) -> &'static str {
        if self.leaves_count() <= 256 { "u8" } else { "u16" }
    }

    fn size(&self) -> usize {
        let w = |t: &str| if t == "u8" { 1 } else { 2 };
        self.root.len() * w(self.root_type()) + self.mid.len() * w(self.mid_type()) + self.leaf.len()
    }

    fn get(&self, cp: usize) -> u8 {
        let m = self.root[cp >> (self.mid_bits + self.leaf_bits)] as usize;
        let l = self.mid[(m << self.mid_bits) | ((cp >> self.leaf_bits) & ((1 << self.mid_bits) - 1))] as usize;
        self.leaf[(l << self.leaf_bits) | (cp & ((1 << self.leaf_bits) - 1))]
    }
}
