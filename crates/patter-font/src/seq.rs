//! Emoji sequences (M7): the one glyph a color font has for a flag, a skin
//! tone, a ZWJ sequence or a keycap (ligatures for code are `shape.rs`):
//! the code points of one cluster, mapped to glyphs, run through the font's
//! ligatures, and used only if a single glyph comes out.
//!
//! Two kinds of fonts:
//! - **`GSUB`** (Noto Color Emoji, Twemoji): the ligature lookups (type 4,
//!   also inside extension lookups, type 7) of the `ccmp`, `liga`, `rlig`
//!   and `clig` features, in lookup order. Variation selectors are left out
//!   of the input, as HarfBuzz skips default-ignorable code points while
//!   matching (Noto's ligatures have none).
//! - **`morx`** (Apple Color Emoji): Apple's extended state machines, the
//!   subtable types its emoji use by default: non-contextual (4), ligature
//!   (2) and contextual (1). Subtables are chosen by the chain's default
//!   flags (no features are switched). The input keeps every code point the
//!   font maps (the tables were made for what Core Text feeds them).
//!
//! The tables are read from the raw file (`Font::data`). Every read is
//! bounds checked and every loop bounded; a damaged table gives no ligature.

use alloc::vec::Vec;

use turbo_ferret_ttf::Font;

pub(crate) fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    let b = d.get(o..o.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

pub(crate) fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    let b = d.get(o..o.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The bytes of table `tag` of face `index` of a font file.
pub(crate) fn table<'a>(d: &'a [u8], index: u32, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let base = if d.get(..4)? == b"ttcf" { u32_at(d, 12 + 4 * index as usize)? as usize } else { 0 };
    let n = u16_at(d, base + 4)? as usize;
    let want = u32::from_be_bytes(*tag);
    for i in 0..n.min(512) {
        let rec = base + 12 + i * 16;
        if u32_at(d, rec)? == want {
            let off = u32_at(d, rec + 8)? as usize;
            let len = u32_at(d, rec + 12)? as usize;
            return d.get(off..off.checked_add(len)?);
        }
    }
    None
}

/// Most glyphs in a sequence (the longest emoji sequences have 10 code
/// points; tag sequences such as subdivision flags 7).
const MAX_INPUT: usize = 16;

/// The single glyph `font` (face `index` of its file) has for the cluster
/// `text`, if its ligatures make one of it; `None` for a single code point
/// (nothing to do), a code point the font lacks, or no ligature.
pub fn ligature(font: &Font, index: u32, text: &str) -> Option<u16> {
    let d = font.data();
    if let Some(gsub) = table(d, index, b"GSUB") {
        let glyphs = glyphs(font, text, true)?;
        return single(gsub_ligate(gsub, glyphs)?);
    }
    let morx = table(d, index, b"morx")?;
    let glyphs = glyphs(font, text, false)?;
    single(morx_ligate(morx, font.num_glyphs(), glyphs)?)
}

/// The cluster's glyphs: every code point mapped, variation selectors left
/// out if `skip_vs`; `None` if there is nothing to join or one is missing.
fn glyphs(font: &Font, text: &str, skip_vs: bool) -> Option<Vec<u16>> {
    let mut out = Vec::new();
    for c in text.chars() {
        let vs = matches!(c, '\u{FE00}'..='\u{FE0F}');
        if vs && (skip_vs || font.glyph_index(c).is_none()) {
            continue;
        }
        out.push(font.glyph_index(c)?);
        if out.len() > MAX_INPUT {
            return None;
        }
    }
    (out.len() >= 2).then_some(out)
}

fn single(glyphs: Vec<u16>) -> Option<u16> {
    match glyphs.as_slice() {
        [g] => Some(*g),
        _ => None,
    }
}

// --- GSUB ------------------------------------------------------------------

/// Index of `glyph` in a coverage table.
pub(crate) fn coverage(t: &[u8], glyph: u16) -> Option<usize> {
    match u16_at(t, 0)? {
        1 => {
            let n = u16_at(t, 2)? as usize;
            // Sorted: binary search.
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let g = u16_at(t, 4 + 2 * mid)?;
                match g.cmp(&glyph) {
                    core::cmp::Ordering::Equal => return Some(mid),
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                }
            }
            None
        }
        2 => {
            let n = u16_at(t, 2)? as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = 4 + 6 * mid;
                let (start, end, first) = (u16_at(t, r)?, u16_at(t, r + 2)?, u16_at(t, r + 4)?);
                if glyph < start {
                    hi = mid;
                } else if glyph > end {
                    lo = mid + 1;
                } else {
                    return Some(first as usize + (glyph - start) as usize);
                }
            }
            None
        }
        _ => None,
    }
}

/// The ligature lookups of the features that make emoji sequences, in
/// lookup order.
fn gsub_lookups(g: &[u8]) -> Option<Vec<u16>> {
    let features = g.get(u16_at(g, 6)? as usize..)?;
    let mut lookups = Vec::new();
    for i in 0..(u16_at(features, 0)? as usize).min(512) {
        let rec = 2 + 6 * i;
        let tag = features.get(rec..rec + 4)?;
        if !matches!(tag, b"ccmp" | b"liga" | b"rlig" | b"clig") {
            continue;
        }
        let f = features.get(u16_at(features, rec + 4)? as usize..)?;
        for k in 0..(u16_at(f, 2)? as usize).min(512) {
            lookups.push(u16_at(f, 4 + 2 * k)?);
        }
    }
    lookups.sort_unstable();
    lookups.dedup();
    Some(lookups)
}

fn gsub_ligate(g: &[u8], mut glyphs: Vec<u16>) -> Option<Vec<u16>> {
    let list = g.get(u16_at(g, 8)? as usize..)?;
    for li in gsub_lookups(g)? {
        let lookup = list.get(u16_at(list, 2 + 2 * li as usize)? as usize..)?;
        let (kind, subtables) = (u16_at(lookup, 0)?, u16_at(lookup, 4)? as usize);
        for si in 0..subtables.min(64) {
            let mut sub = lookup.get(u16_at(lookup, 6 + 2 * si)? as usize..)?;
            let mut kind = kind;
            if kind == 7 {
                // Extension: the real type and a 32-bit offset.
                kind = u16_at(sub, 2)?;
                sub = sub.get(u32_at(sub, 4)? as usize..)?;
            }
            if kind == 4 {
                apply_ligatures(sub, &mut glyphs);
            }
        }
    }
    Some(glyphs)
}

/// One ligature subtable over the glyphs, left to right, longest first
/// (the font orders each set by preference).
fn apply_ligatures(sub: &[u8], glyphs: &mut Vec<u16>) -> Option<()> {
    if u16_at(sub, 0)? != 1 {
        return None;
    }
    let cov = sub.get(u16_at(sub, 2)? as usize..)?;
    let sets = u16_at(sub, 4)? as usize;
    let mut i = 0;
    while i < glyphs.len() {
        if let Some(k) = coverage(cov, glyphs[i]).filter(|&k| k < sets) {
            let set = sub.get(u16_at(sub, 6 + 2 * k)? as usize..)?;
            for j in 0..(u16_at(set, 0)? as usize).min(4096) {
                let lig = set.get(u16_at(set, 2 + 2 * j)? as usize..)?;
                let (out, n) = (u16_at(lig, 0)?, u16_at(lig, 2)? as usize);
                if n == 0 || i + n > glyphs.len() {
                    continue;
                }
                let matches = (1..n).all(|m| u16_at(lig, 4 + 2 * (m - 1)) == Some(glyphs[i + m]));
                if matches {
                    glyphs.splice(i..i + n, [out]);
                    break;
                }
            }
        }
        // Past the glyph, substituted or not: a ligature's output is not
        // matched again by the same subtable (OpenType, HarfBuzz), and a
        // one-component ligature covering its own output cannot loop
        // (review 2026-12-01).
        i += 1;
    }
    Some(())
}

// --- morx ------------------------------------------------------------------

/// A deleted glyph (removed when the chain is done).
const DELETED: u16 = 0xFFFF;

/// A value from an AAT lookup table (formats 0, 2, 4, 6, 8, 10); `t` starts
/// at the format.
fn aat_lookup(t: &[u8], glyph: u16, num_glyphs: u16) -> Option<u16> {
    let format = u16_at(t, 0)?;
    match format {
        0 => (glyph < num_glyphs).then(|| u16_at(t, 2 + 2 * glyph as usize)).flatten(),
        2 | 4 | 6 => {
            let unit = u16_at(t, 2)? as usize;
            let n = u16_at(t, 4)? as usize;
            let units = t.get(12..)?;
            // Binary search on the last glyph (format 6: the glyph). A
            // trailing 0xFFFF terminator sorts last and never matches.
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let u = units.get(mid * unit..)?;
                let (last, first) =
                    if format == 6 { (u16_at(u, 0)?, u16_at(u, 0)?) } else { (u16_at(u, 0)?, u16_at(u, 2)?) };
                if glyph > last {
                    lo = mid + 1;
                } else if glyph < first {
                    hi = mid;
                } else {
                    return match format {
                        6 => u16_at(u, 2),
                        2 => u16_at(u, 4),
                        // Format 4: an offset (from the table) to an array of values.
                        _ => u16_at(t, u16_at(u, 4)? as usize + 2 * (glyph - first) as usize),
                    };
                }
            }
            None
        }
        8 => {
            let (first, count) = (u16_at(t, 2)?, u16_at(t, 4)?);
            let i = glyph.checked_sub(first)?;
            (i < count).then(|| u16_at(t, 6 + 2 * i as usize)).flatten()
        }
        10 => {
            let (size, first, count) = (u16_at(t, 2)?, u16_at(t, 4)?, u16_at(t, 6)?);
            let i = glyph.checked_sub(first)? as usize;
            if i >= count as usize {
                return None;
            }
            let o = 8 + i * size as usize;
            match size {
                1 => t.get(o).map(|&b| b as u16),
                2 => u16_at(t, o),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The header shared by the state-machine subtables.
struct StateTable<'a> {
    classes: u32,
    class_table: &'a [u8],
    states: &'a [u8],
    entries: &'a [u8],
}

impl<'a> StateTable<'a> {
    fn new(sub: &'a [u8]) -> Option<StateTable<'a>> {
        let classes = u32_at(sub, 0)?;
        if classes == 0 || classes > 0xFFFF {
            return None;
        }
        Some(StateTable {
            classes,
            class_table: sub.get(u32_at(sub, 4)? as usize..)?,
            states: sub.get(u32_at(sub, 8)? as usize..)?,
            entries: sub.get(u32_at(sub, 12)? as usize..)?,
        })
    }

    /// The class of the glyph at `i` (0 end of text, 1 out of bounds, 2 a
    /// deleted glyph).
    fn class(&self, glyphs: &[u16], i: usize, num_glyphs: u16) -> u16 {
        match glyphs.get(i) {
            None => 0,
            Some(&DELETED) => 2,
            Some(&g) => aat_lookup(self.class_table, g, num_glyphs).unwrap_or(1),
        }
    }

    /// The entry index for `state` and `class`.
    fn entry(&self, state: u16, class: u16) -> Option<u16> {
        u16_at(self.states, 2 * (state as usize * self.classes as usize + class as usize))
    }
}

fn morx_ligate(m: &[u8], num_glyphs: u16, mut glyphs: Vec<u16>) -> Option<Vec<u16>> {
    if u16_at(m, 0)? < 2 {
        return None;
    }
    let mut chain = m.get(8..)?;
    for _ in 0..u32_at(m, 4)?.min(64) {
        let flags = u32_at(chain, 0)?;
        let len = u32_at(chain, 4)? as usize;
        let features = u32_at(chain, 8)? as usize;
        let subtables = u32_at(chain, 12)?;
        let mut sub = chain.get(16 + 12 * features..)?;
        for _ in 0..subtables.min(256) {
            let sub_len = u32_at(sub, 0)? as usize;
            let coverage = u32_at(sub, 4)?;
            let sub_flags = u32_at(sub, 8)?;
            let body = sub.get(12..sub_len.max(12))?;
            // Horizontal text: vertical-only subtables are skipped.
            let horizontal = coverage & 0x8000_0000 == 0 || coverage & 0x2000_0000 != 0;
            if horizontal && sub_flags & flags != 0 {
                let reverse = coverage & 0x4000_0000 != 0 && coverage & 0x1000_0000 == 0;
                if reverse {
                    glyphs.reverse();
                }
                match coverage & 0xFF {
                    1 => contextual(body, num_glyphs, &mut glyphs)?,
                    2 => ligatures(body, num_glyphs, &mut glyphs)?,
                    4 => {
                        for g in glyphs.iter_mut().filter(|g| **g != DELETED) {
                            if let Some(n) = aat_lookup(body, *g, num_glyphs) {
                                *g = n;
                            }
                        }
                    }
                    _ => {}
                }
                if reverse {
                    glyphs.reverse();
                }
            }
            sub = sub.get(sub_len.max(12)..)?;
        }
        chain = chain.get(len.max(16)..)?;
    }
    glyphs.retain(|&g| g != DELETED);
    Some(glyphs)
}

/// Most steps of a state machine over one sequence (an entry that does not
/// advance could otherwise loop for ever).
fn max_steps(len: usize) -> usize {
    (len + 1) * 16
}

/// A contextual subtable (type 1): substitutions at a marked glyph and the
/// current one.
fn contextual(body: &[u8], num_glyphs: u16, glyphs: &mut [u16]) -> Option<()> {
    let st = StateTable::new(body)?;
    let subst = body.get(u32_at(body, 16)? as usize..)?;
    let substitute = |g: u16, idx: u16| -> Option<u16> {
        let table = subst.get(u32_at(subst, 4 * idx as usize)? as usize..)?;
        aat_lookup(table, g, num_glyphs)
    };
    let (mut state, mut i, mut mark) = (0u16, 0usize, None::<usize>);
    for _ in 0..max_steps(glyphs.len()) {
        let class = st.class(glyphs, i, num_glyphs);
        let e = st.entries.get(st.entry(state, class)? as usize * 8..)?;
        let (next, flags, mark_idx, cur_idx) = (u16_at(e, 0)?, u16_at(e, 2)?, u16_at(e, 4)?, u16_at(e, 6)?);
        if mark_idx != 0xFFFF
            && let Some(m) = mark
            && let Some(n) = substitute(glyphs[m], mark_idx)
        {
            glyphs[m] = n;
        }
        if cur_idx != 0xFFFF
            && i < glyphs.len()
            && let Some(n) = substitute(glyphs[i], cur_idx)
        {
            glyphs[i] = n;
        }
        if flags & 0x8000 != 0 && i < glyphs.len() {
            mark = Some(i);
        }
        state = next;
        if flags & 0x4000 == 0 {
            if i >= glyphs.len() {
                return Some(());
            }
            i += 1;
        }
    }
    Some(())
}

/// A ligature subtable (type 2): components are pushed as the machine
/// passes them; an action pops them, sums their component values into a
/// ligature index and stores the ligature at the last one popped (the
/// first of the sequence), deleting the others.
fn ligatures(body: &[u8], num_glyphs: u16, glyphs: &mut [u16]) -> Option<()> {
    let st = StateTable::new(body)?;
    let actions = body.get(u32_at(body, 16)? as usize..)?;
    let components = body.get(u32_at(body, 20)? as usize..)?;
    let ligs = body.get(u32_at(body, 24)? as usize..)?;
    let mut stack: Vec<usize> = Vec::new();
    let (mut state, mut i) = (0u16, 0usize);
    for _ in 0..max_steps(glyphs.len()) {
        let class = st.class(glyphs, i, num_glyphs);
        let e = st.entries.get(st.entry(state, class)? as usize * 6..)?;
        let (next, flags, action) = (u16_at(e, 0)?, u16_at(e, 2)?, u16_at(e, 4)?);
        if flags & 0x8000 != 0 && i < glyphs.len() {
            // setComponent (once per glyph: an entry that does not advance
            // may set it again).
            if stack.last() == Some(&i) {
                stack.pop();
            }
            if stack.len() == 64 {
                stack.remove(0);
            }
            stack.push(i);
        }
        if flags & 0x2000 != 0 {
            // performAction.
            let (mut a, mut index) = (action as usize, 0u32);
            let mut stored = Vec::new();
            for _ in 0..64 {
                let Some(pos) = stack.pop() else { break };
                let act = u32_at(actions, 4 * a)?;
                // A 30-bit signed offset added to the glyph.
                let offset = ((act & 0x3FFF_FFFF) << 2) as i32 >> 2;
                let ci = (glyphs[pos] as i32).checked_add(offset)?;
                index = index.wrapping_add(u16_at(components, 2 * usize::try_from(ci).ok()?)? as u32);
                if act & 0xC000_0000 != 0 {
                    // store or last: the ligature goes here.
                    glyphs[pos] = u16_at(ligs, 2 * index as usize)?;
                    stored.push(pos);
                    index = 0;
                } else {
                    glyphs[pos] = DELETED;
                }
                if act & 0x8000_0000 != 0 {
                    break;
                }
                a += 1;
            }
            // Stored ligatures are components for later actions.
            for p in stored.into_iter().rev() {
                stack.push(p);
            }
        }
        state = next;
        if flags & 0x4000 == 0 {
            if i >= glyphs.len() {
                return Some(());
            }
            i += 1;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_formats() {
        // Format 1: glyphs 3, 7, 9.
        let f1 = [0, 1, 0, 3, 0, 3, 0, 7, 0, 9];
        assert_eq!([3, 7, 9, 8].map(|g| coverage(&f1, g)), [Some(0), Some(1), Some(2), None]);
        // Format 2: 10..=12 from index 0, 20..=20 from index 3.
        let f2 = [0, 2, 0, 2, 0, 10, 0, 12, 0, 0, 0, 20, 0, 20, 0, 3];
        assert_eq!([10, 12, 20, 13].map(|g| coverage(&f2, g)), [Some(0), Some(2), Some(3), None]);
    }

    #[test]
    fn aat_lookup_formats() {
        // Format 8: first 5, values for 5..=7.
        let f8 = [0, 8, 0, 5, 0, 3, 0, 50, 0, 60, 0, 70];
        assert_eq!([4, 5, 7, 8].map(|g| aat_lookup(&f8, g, 100)), [None, Some(50), Some(70), None]);
        // Format 2: segments [2..=4] -> 9, [10..=11] -> 8, then a terminator.
        let f2 =
            [0, 2, 0, 6, 0, 3, 0, 12, 0, 1, 0, 6, 0, 4, 0, 2, 0, 9, 0, 11, 0, 10, 0, 8, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
        assert_eq!(
            [1, 2, 4, 10, 11, 12].map(|g| aat_lookup(&f2, g, 100)),
            [None, Some(9), Some(9), Some(8), Some(8), None]
        );
        // Format 0: one value per glyph.
        assert_eq!(aat_lookup(&[0, 0, 0, 7, 0, 9], 1, 2), Some(9));
        assert_eq!(aat_lookup(&[0, 0, 0, 7, 0, 9], 2, 2), None);
    }

    /// Noto Color Emoji (`GSUB`): the subset's ligature glyph ids (from
    /// fontTools' listing when the subset was made, `make-emoji-seq-subset.py`).
    #[test]
    fn noto_color_emoji_sequences() {
        let data = include_bytes!("../../../tests/fonts/PatterTestEmojiSeq.ttf").to_vec();
        let font = Font::parse(data).unwrap();
        for (text, want) in [
            ("\u{1F1FA}\u{1F1F8}", Some(30)),                // flag: US
            ("\u{1F1EF}\u{1F1F5}", Some(26)),                // flag: JP
            ("\u{1F44D}\u{1F3FD}", Some(33)),                // skin tone
            ("\u{1F468}\u{200D}\u{2695}\u{FE0F}", Some(34)), // VS16 skipped
            ("\u{1F468}\u{200D}\u{2695}", Some(34)),
            ("\u{1F468}\u{1F3FD}\u{200D}\u{2695}\u{FE0F}", Some(37)),
            ("1\u{FE0F}\u{20E3}", Some(24)),                  // keycap
            ("\u{2764}\u{FE0F}\u{200D}\u{1F525}", Some(25)),  // heart on fire
            ("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}", Some(31)), // rainbow flag
            ("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}", Some(32)), // England
            ("\u{1F468}\u{200D}\u{2764}\u{FE0F}\u{200D}\u{1F468}", Some(35)), // couple with heart
            ("\u{1F600}", None),
            ("\u{1F1FA}", None),
            ("\u{1F1FA}\u{1F1FA}", None), // no such flag
            ("\u{1F44D}\u{1F3FB}", None), // a tone the subset lacks
        ] {
            assert_eq!(ligature(&font, 0, text), want, "{text:?}");
        }
    }

    /// Glyph names from a `post` table of format 2 (test oracle).
    fn glyph_names(font: &Font, index: u32) -> alloc::vec::Vec<alloc::string::String> {
        let post = table(font.data(), index, b"post").unwrap();
        assert_eq!(u32_at(post, 0), Some(0x0002_0000));
        let n = u16_at(post, 32).unwrap() as usize;
        let ids: Vec<u16> = (0..n).map(|i| u16_at(post, 34 + 2 * i).unwrap()).collect();
        let mut strings = Vec::new();
        let mut p = 34 + 2 * n;
        while p < post.len() {
            let l = post[p] as usize;
            strings.push(alloc::string::String::from_utf8_lossy(&post[p + 1..p + 1 + l]).into_owned());
            p += 1 + l;
        }
        ids.iter().map(|&i| if i >= 258 { strings[i as usize - 258].clone() } else { alloc::format!("#{i}") }).collect()
    }

    /// Apple Color Emoji (macOS, `morx`): sequences become the glyphs its
    /// names say. Skipped where the font is not installed.
    #[test]
    fn apple_color_emoji_sequences() {
        extern crate std;
        let Ok(data) = std::fs::read("/System/Library/Fonts/Apple Color Emoji.ttc") else {
            std::eprintln!("Apple Color Emoji not installed: skipped");
            return;
        };
        let font = Font::parse_index(data, 0).unwrap();
        let names = glyph_names(&font, 0);
        let name = |text: &str| ligature(&font, 0, text).map(|g| names[g as usize].clone());
        for (text, want) in [
            ("\u{1F1FA}\u{1F1F8}", "u1F1FA_u1F1F8"),                 // flag: US
            ("\u{1F1EF}\u{1F1F5}", "u1F1EF_u1F1F5"),                 // flag: JP
            ("\u{1F44D}\u{1F3FD}", "u1F44D.3"),                      // thumbs up, medium skin tone
            ("\u{1F468}\u{200D}\u{2695}\u{FE0F}", "u1F468_u2695.0"), // man health worker
            ("\u{1F468}\u{1F3FF}\u{200D}\u{2695}\u{FE0F}", "u1F468_u2695.5"),
            ("1\u{FE0F}\u{20E3}", "u0031_u20E3"),                    // keycap 1
            ("\u{2764}\u{FE0F}\u{200D}\u{1F525}", "u2764_u1F525"),   // heart on fire
            ("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}", "u1F3F3_u1F308"), // rainbow flag
            (
                "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
                "u1F3F4_uE0067_uE0062_uE0065_uE006E_uE0067_uE007F",
            ), // flag: England (tag sequence)
            ("\u{1F9D1}\u{1F3FB}\u{200D}\u{1F91D}\u{200D}\u{1F9D1}\u{1F3FC}", "u1F9D1_u1F91D_u1F9D1.12"),
        ] {
            assert_eq!(name(text).as_deref(), Some(want), "{text:?}");
        }
        // Not sequences, or not in the font: no ligature.
        assert_eq!(name("\u{1F600}"), None);
        assert_eq!(name("\u{1F600}\u{1F600}"), None);
        assert_eq!(name("\u{1F1FA}"), None);
    }

    /// Apple's real `morx`, damaged: the state machines stop (bounded
    /// steps, checked reads) instead of panicking or looping.
    /// `MORX_FUZZ_ITER` runs (default 300). macOS only.
    #[test]
    fn damaged_morx_never_panics() {
        extern crate std;
        let Ok(data) = std::fs::read("/System/Library/Fonts/Apple Color Emoji.ttc") else { return };
        let font = Font::parse_index(data, 0).unwrap();
        let morx = table(font.data(), 0, b"morx").unwrap().to_vec();
        let inputs: Vec<Vec<u16>> =
            ["\u{1F1FA}\u{1F1F8}", "\u{1F44D}\u{1F3FD}", "\u{1F468}\u{200D}\u{2695}\u{FE0F}", "1\u{FE0F}\u{20E3}"]
                .iter()
                .filter_map(|t| glyphs(&font, t, false))
                .collect();
        let iterations = std::env::var("MORX_FUZZ_ITER").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..iterations {
            let mut m = morx.clone();
            for _ in 0..1 + next() % 32 {
                let i = (next() % m.len() as u64) as usize;
                m[i] = next() as u8;
            }
            if next() % 4 == 0 {
                m.truncate((next() % m.len() as u64) as usize);
            }
            for g in &inputs {
                let _ = morx_ligate(&m, font.num_glyphs(), g.clone());
            }
        }
    }

    #[test]
    fn garbage_gives_nothing() {
        assert!(gsub_ligate(&[0; 4], alloc::vec![1, 2]).is_none());
        assert!(morx_ligate(&[0, 2, 0, 0, 0, 0, 0, 1, 0xFF], 10, alloc::vec![1, 2]).is_none());
        assert_eq!(table(b"ttcf\0\0\0\0\0\0\0\x05", 3, b"GSUB"), None);
    }

    /// Review (2026-12-01): a ligature of one component whose output is covered by the
    /// same subtable (here: glyph 5 -> 5) must not loop for ever.
    #[test]
    fn one_component_ligature_terminates() {
        extern crate std;
        // Format 1; coverage at 8 (glyph 5); one set at 14 with one ligature
        // at 18: glyph 5, component count 1.
        let sub: &'static [u8] = &[0, 1, 0, 8, 0, 1, 0, 14, 0, 1, 0, 1, 0, 5, 0, 1, 0, 4, 0, 5, 0, 1];
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut glyphs = alloc::vec![5u16, 6];
            apply_ligatures(sub, &mut glyphs);
            let _ = tx.send(glyphs);
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(got.ok(), Some(alloc::vec![5, 6]), "apply_ligatures did not return within 5 s");
    }
}
