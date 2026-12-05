//! Ligatures for code (D-149): what a font's `calt`, `liga` and `clig`
//! features make of a run of characters, as one glyph per cell.
//!
//! Fonts made for code (Fira Code, JetBrains Mono, Cascadia Code, Victor
//! Mono, Monaspace) draw `->`, `!=` or `===` without changing how many
//! glyphs there are: each character becomes a piece (a blank, then a wide
//! glyph drawing back over it), so the grid, the cursor and selection stay
//! as they are and only the glyph in some cells changes. A font that merges
//! characters into one glyph (a ligature, lookup type 4) has it drawn in the
//! first cell and nothing in the others; one that splits a glyph back into
//! as many as the cells it came from (Monaspace) is mapped one per cell.
//! Anything that does not map onto the cells it came from (one character
//! becoming three glyphs) leaves the run as it was.
//!
//! This is not shaping for scripts that need it (Devanagari, Arabic): no
//! positioning (`GPOS`), no reordering, only substitutions, only for the
//! default language of `DFLT` (else `latn`).
//!
//! What is read: the script and feature lists, then the lookups in lookup
//! order, each over the whole run (as HarfBuzz does). Lookup types 1
//! (single), 2 (multiple), 4 (ligature), 5 (contextual), 6 (chaining
//! contextual) and 7 (extension); 3 (alternates, not used by default) and 8
//! (reverse chaining) are passed over. Lookup flags that skip glyphs by
//! their class in `GDEF` (marks, ligatures, bases, mark filtering sets,
//! mark attachment types) are followed.
//!
//! The tables are read from the font file as it is: every read is bounds
//! checked, every loop bounded, nested lookups go eight deep at most, and a
//! run takes a bounded amount of work; a damaged table leaves the run as
//! it was.

use alloc::vec::Vec;

use crate::seq::{coverage, u16_at, u32_at};

/// The features applied (a coding font's ligatures are in `calt`; some put
/// them in `liga`).
const FEATURES: [&[u8; 4]; 3] = [b"calt", b"liga", b"clig"];
/// Nested lookups (a contextual lookup calling one that calls another).
const MAX_DEPTH: usize = 8;
/// Glyphs a run may grow to (multiple substitutions).
const MAX_GLYPHS: usize = 512;
/// Steps of work a run may take (subtables tried, glyphs matched).
const BUDGET: usize = 400_000;

/// The coverage entries read for a face's digests ([`Shaper::new`]): a
/// lookup read after them takes every glyph as one it may start at. The
/// fonts in `fonts/` read 600 to 1,300; a hostile table could make it
/// 10¹⁰ (the review of 2026-12-04: minutes on the thread that draws).
const DIGEST_BUDGET: usize = 1 << 20;
/// Glyphs matched by one rule (input, backtrack or lookahead).
const MAX_CONTEXT: usize = 64;

/// A quick test of whether a glyph may be covered by a lookup: three masks
/// of the glyph id's bits at different shifts (HarfBuzz's set digest). A
/// glyph that fails it is not in the lookup's first coverage.
#[derive(Clone, Copy, Debug, Default)]
struct Digest([u64; 3]);

const SHIFTS: [u32; 3] = [0, 4, 9];

impl Digest {
    const ALL: Digest = Digest([u64::MAX; 3]);

    fn add(&mut self, g: u16) {
        for (m, s) in self.0.iter_mut().zip(SHIFTS) {
            *m |= 1 << ((g as u32 >> s) & 63);
        }
    }

    fn add_range(&mut self, a: u16, b: u16) {
        for (m, s) in self.0.iter_mut().zip(SHIFTS) {
            let (x, y) = (a as u32 >> s, b as u32 >> s);
            if y - x >= 63 {
                *m = u64::MAX;
            } else {
                for v in x..=y {
                    *m |= 1 << (v & 63);
                }
            }
        }
    }

    fn may(&self, g: u16) -> bool {
        self.0.iter().zip(SHIFTS).all(|(m, s)| m & (1 << ((g as u32 >> s) & 63)) != 0)
    }
}

/// What a face's ligature features apply, read once per face.
#[derive(Clone, Debug)]
pub(crate) struct Shaper {
    /// The lookups, in lookup order, each with the digest of the glyphs it
    /// may start at.
    lookups: Vec<(u16, Digest)>,
}

impl Shaper {
    /// The ligature lookups of `gsub` (a `GSUB` table), or `None` if it has
    /// none (most fonts).
    pub(crate) fn new(gsub: &[u8]) -> Option<Shaper> {
        let lookups = feature_lookups(gsub)?;
        let list = gsub.get(u16_at(gsub, 8)? as usize..)?;
        let mut budget = DIGEST_BUDGET;
        let lookups: Vec<(u16, Digest)> =
            lookups.into_iter().map(|li| (li, digest(list, li, &mut budget).unwrap_or(Digest::ALL))).collect();
        (!lookups.is_empty()).then_some(Shaper { lookups })
    }
}

/// The script table to use: `latn`, else `DFLT`, else `dflt`, as
/// HarfBuzz chooses for Latin text (what `tests/data/ligatures.txt` was
/// made with). Code is Latin text with symbols; `DFLT` first missed a
/// `latn` table's ligatures where the two differ (the review of
/// 2026-12-04).
fn script(g: &[u8]) -> Option<&[u8]> {
    let list = g.get(u16_at(g, 4)? as usize..)?;
    let n = u16_at(list, 0)? as usize;
    for want in [b"latn", b"DFLT", b"dflt"] {
        for i in 0..n {
            let rec = 2 + 6 * i;
            if list.get(rec..rec + 4)? == want {
                return list.get(u16_at(list, rec + 4)? as usize..);
            }
        }
    }
    None
}

/// The lookups of [`FEATURES`] in the script's default language, sorted.
fn feature_lookups(g: &[u8]) -> Option<Vec<u16>> {
    let script = script(g)?;
    let lang = script.get(u16_at(script, 0)? as usize..)?;
    if u16_at(script, 0)? == 0 {
        return None; // no default language
    }
    let features = g.get(u16_at(g, 6)? as usize..)?;
    let n_features = u16_at(features, 0)? as usize;
    // Every lookup index once (a set of the 65,536 there can be): the
    // features may list them many times over.
    let mut seen = alloc::vec![0u64; 1024];
    let mut lookups = Vec::new();
    // Every index read is a step of the budget: a language may list a
    // feature 65,535 times and the feature a lookup as often (4·10⁹ reads,
    // seconds on the drawing thread; the review of 2026-12-04, after the
    // caps went in D-162). Past it, no ligatures.
    let mut budget = DIGEST_BUDGET;
    for k in 0..u16_at(lang, 4)? as usize {
        budget = budget.checked_sub(1)?;
        let fi = u16_at(lang, 6 + 2 * k)? as usize;
        if fi >= n_features {
            continue;
        }
        let rec = 2 + 6 * fi;
        let tag = features.get(rec..rec + 4)?;
        if !FEATURES.iter().any(|t| &t[..] == tag) {
            continue;
        }
        let f = features.get(u16_at(features, rec + 4)? as usize..)?;
        for j in 0..u16_at(f, 2)? as usize {
            budget = budget.checked_sub(1)?;
            let li = u16_at(f, 4 + 2 * j)?;
            let (word, bit) = (li as usize / 64, 1u64 << (li % 64));
            if seen[word] & bit == 0 {
                seen[word] |= bit;
                lookups.push(li);
            }
        }
    }
    lookups.sort_unstable();
    Some(lookups)
}

/// A lookup's type, flags and subtables (extensions resolved one by one in
/// [`Lookup::subtable`]).
struct Lookup<'a> {
    table: &'a [u8],
    kind: u16,
    flag: u16,
    count: usize,
    /// The mark filtering set's index (flag 0x10).
    filter: Option<u16>,
}

impl<'a> Lookup<'a> {
    fn get(list: &'a [u8], index: u16) -> Option<Lookup<'a>> {
        if index >= u16_at(list, 0)? {
            return None;
        }
        let table = list.get(u16_at(list, 2 + 2 * index as usize)? as usize..)?;
        // Every subtable (the work of trying them is the budget's); the
        // mark filtering set follows the last of them.
        let (kind, flag, count) = (u16_at(table, 0)?, u16_at(table, 2)?, u16_at(table, 4)? as usize);
        let filter = if flag & 0x10 != 0 { u16_at(table, 6 + 2 * count) } else { None };
        Some(Lookup { table, kind, flag, count, filter })
    }

    /// Subtable `i` and its type (an extension's real one).
    fn subtable(&self, i: usize) -> Option<(u16, &'a [u8])> {
        let sub = self.table.get(u16_at(self.table, 6 + 2 * i)? as usize..)?;
        if self.kind == 7 {
            let kind = u16_at(sub, 2)?;
            if kind == 7 {
                return None;
            }
            return Some((kind, sub.get(u32_at(sub, 4)? as usize..)?));
        }
        Some((self.kind, sub))
    }
}

/// The digest of the glyphs a lookup may start at: every subtable's first
/// coverage.
fn digest(list: &[u8], index: u16, budget: &mut usize) -> Option<Digest> {
    let l = Lookup::get(list, index)?;
    let mut d = Digest::default();
    for i in 0..l.count {
        *budget = budget.checked_sub(1)?;
        let (kind, sub) = l.subtable(i)?;
        let cov = match (kind, u16_at(sub, 0)?) {
            (1 | 2 | 4, _) | (5 | 6, 1 | 2) => u16_at(sub, 2)?,
            (5, 3) => u16_at(sub, 6)?,
            (6, 3) => {
                let back = u16_at(sub, 2)? as usize;
                if u16_at(sub, 4 + 2 * back)? == 0 {
                    continue;
                }
                u16_at(sub, 6 + 2 * back)?
            }
            _ => continue,
        };
        digest_coverage(sub.get(cov as usize..)?, &mut d, budget)?;
    }
    Some(d)
}

/// Adds a coverage table's glyphs to `d`; `None` if it is damaged or the
/// budget runs out (the caller then takes every glyph).
fn digest_coverage(t: &[u8], d: &mut Digest, budget: &mut usize) -> Option<()> {
    let n = u16_at(t, 2)? as usize;
    *budget = budget.checked_sub(n)?;
    match u16_at(t, 0)? {
        1 => (0..n).try_for_each(|i| {
            d.add(u16_at(t, 4 + 2 * i)?);
            Some(())
        }),
        2 => (0..n).try_for_each(|i| {
            let (a, b) = (u16_at(t, 4 + 6 * i)?, u16_at(t, 6 + 6 * i)?);
            if a <= b {
                d.add_range(a, b);
            }
            Some(())
        }),
        _ => None,
    }
}

/// The class of `glyph` in a class definition table (0 if it has none).
fn class(t: &[u8], glyph: u16) -> u16 {
    let found = || -> Option<u16> {
        match u16_at(t, 0)? {
            1 => {
                let (start, n) = (u16_at(t, 2)?, u16_at(t, 4)?);
                let i = glyph.checked_sub(start)?;
                if i < n { u16_at(t, 6 + 2 * i as usize) } else { None }
            }
            2 => {
                let n = u16_at(t, 2)? as usize;
                let (mut lo, mut hi) = (0, n);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let r = 4 + 6 * mid;
                    let (a, b) = (u16_at(t, r)?, u16_at(t, r + 2)?);
                    if glyph < a {
                        hi = mid;
                    } else if glyph > b {
                        lo = mid + 1;
                    } else {
                        return u16_at(t, r + 4);
                    }
                }
                None
            }
            _ => None,
        }
    };
    found().unwrap_or(0)
}

/// One glyph of a run: its id, the first cell it came from and how many
/// (more than one after a ligature).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Glyph {
    pub id: u16,
    pub cell: u16,
    pub span: u16,
}

/// What shaping needs besides the run.
struct Ctx<'a> {
    list: &'a [u8],
    gdef: Option<&'a [u8]>,
    budget: usize,
}

impl Ctx<'_> {
    fn spend(&mut self, n: usize) -> Option<()> {
        self.budget = self.budget.checked_sub(n)?;
        Some(())
    }

    /// Whether a lookup with `flag` (and mark filtering set `filter`)
    /// passes over `glyph`.
    fn skips(&self, flag: u16, filter: Option<u16>, glyph: u16) -> bool {
        if flag & 0xFF1E == 0 {
            return false;
        }
        let Some(gdef) = self.gdef else { return false };
        let classes = u16_at(gdef, 4).filter(|&o| o != 0).and_then(|o| gdef.get(o as usize..));
        let c = classes.map_or(0, |t| class(t, glyph));
        match c {
            1 => flag & 0x2 != 0,
            2 => flag & 0x4 != 0,
            3 => {
                if flag & 0x8 != 0 {
                    return true;
                }
                if flag & 0x10 != 0 {
                    return !in_mark_set(gdef, filter, glyph);
                }
                let kind = flag >> 8;
                if kind != 0 {
                    let attach = u16_at(gdef, 10).filter(|&o| o != 0).and_then(|o| gdef.get(o as usize..));
                    return attach.map_or(0, |t| class(t, glyph)) != kind;
                }
                false
            }
            _ => false,
        }
    }
}

/// Whether `glyph` is in `GDEF`'s mark glyph set `set` (version 1.2).
fn in_mark_set(gdef: &[u8], set: Option<u16>, glyph: u16) -> bool {
    let found = || -> Option<bool> {
        if u16_at(gdef, 2)? < 2 {
            return None;
        }
        let sets = gdef.get(u16_at(gdef, 12).filter(|&o| o != 0)? as usize..)?;
        let set = set? as usize;
        if set >= u16_at(sets, 2)? as usize {
            return None;
        }
        let cov = sets.get(u32_at(sets, 4 + 4 * set)? as usize..)?;
        Some(coverage(cov, glyph).is_some())
    };
    found().unwrap_or(false)
}

/// Applies the shaper's lookups to `run`, in place. Returns `None` if the
/// work ran out or a table was damaged (the caller then leaves the run as
/// it was).
pub(crate) fn shape(sh: &Shaper, gsub: &[u8], gdef: Option<&[u8]>, run: &mut Vec<Glyph>) -> Option<()> {
    let list = gsub.get(u16_at(gsub, 8)? as usize..)?;
    let mut ctx = Ctx { list, gdef, budget: BUDGET };
    for &(li, d) in &sh.lookups {
        if !run.iter().any(|g| d.may(g.id)) {
            continue;
        }
        let Some(l) = Lookup::get(list, li) else { continue };
        let mut i = 0;
        while i < run.len() {
            ctx.spend(1)?;
            if !d.may(run[i].id) || ctx.skips(l.flag, l.filter, run[i].id) {
                i += 1;
                continue;
            }
            i = match apply(&mut ctx, &l, i, run, 0)? {
                Some(next) => next.max(i + 1),
                None => i + 1,
            };
        }
    }
    Some(())
}

/// Tries the lookup's subtables at `i` until one applies; the position to
/// go on from if one did. `None` (outer): out of work.
fn apply(ctx: &mut Ctx<'_>, l: &Lookup<'_>, i: usize, run: &mut Vec<Glyph>, depth: usize) -> Option<Option<usize>> {
    for s in 0..l.count {
        ctx.spend(1)?;
        let Some((kind, sub)) = l.subtable(s) else { continue };
        let done = match kind {
            1 => single(sub, i, run),
            2 => multiple(sub, i, run),
            4 => ligature(ctx, l, sub, i, run)?,
            5 => context(ctx, l, sub, i, run, depth)?,
            6 => chain(ctx, l, sub, i, run, depth)?,
            _ => None,
        };
        if done.is_some() {
            return Some(done);
        }
    }
    Some(None)
}

fn single(sub: &[u8], i: usize, run: &mut [Glyph]) -> Option<usize> {
    let g = run[i].id;
    let k = coverage(sub.get(u16_at(sub, 2)? as usize..)?, g)?;
    run[i].id = match u16_at(sub, 0)? {
        1 => g.wrapping_add(u16_at(sub, 4)?),
        2 => {
            if k >= u16_at(sub, 4)? as usize {
                return None;
            }
            u16_at(sub, 6 + 2 * k)?
        }
        _ => return None,
    };
    Some(i + 1)
}

fn multiple(sub: &[u8], i: usize, run: &mut Vec<Glyph>) -> Option<usize> {
    if u16_at(sub, 0)? != 1 {
        return None;
    }
    let k = coverage(sub.get(u16_at(sub, 2)? as usize..)?, run[i].id)?;
    if k >= u16_at(sub, 4)? as usize {
        return None;
    }
    let seq = sub.get(u16_at(sub, 6 + 2 * k)? as usize..)?;
    let n = u16_at(seq, 0)? as usize;
    if n == 0 || n > 16 || run.len() + n - 1 > MAX_GLYPHS {
        return None;
    }
    let mut out = [Glyph { id: 0, ..run[i] }; 16];
    for (j, o) in out.iter_mut().enumerate().take(n) {
        o.id = u16_at(seq, 2 + 2 * j)?;
    }
    run.splice(i..i + 1, out[..n].iter().copied());
    Some(i + n)
}

/// The next glyph after `p` that a lookup with `l`'s flags looks at.
/// Every glyph looked at is a step of the budget (a `GDEF` that makes
/// most glyphs skipped made one word walk the rest of it at every step:
/// the review of 2026-12-04); out of it, none (and the caller's next
/// `spend` ends the run).
fn next(ctx: &mut Ctx<'_>, l: &Lookup<'_>, run: &[Glyph], mut p: usize) -> Option<usize> {
    loop {
        p += 1;
        if p >= run.len() {
            return None;
        }
        ctx.budget = ctx.budget.checked_sub(1)?;
        if !ctx.skips(l.flag, l.filter, run[p].id) {
            return Some(p);
        }
    }
}

/// The previous glyph before `p` that `l` looks at.
fn prev(ctx: &mut Ctx<'_>, l: &Lookup<'_>, run: &[Glyph], mut p: usize) -> Option<usize> {
    loop {
        p = p.checked_sub(1)?;
        ctx.budget = ctx.budget.checked_sub(1)?;
        if !ctx.skips(l.flag, l.filter, run[p].id) {
            return Some(p);
        }
    }
}

fn ligature(ctx: &mut Ctx<'_>, l: &Lookup<'_>, sub: &[u8], i: usize, run: &mut Vec<Glyph>) -> Option<Option<usize>> {
    if u16_at(sub, 0) != Some(1) {
        return Some(None);
    }
    let Some(k) = sub.get(u16_at(sub, 2).unwrap_or(0) as usize..).and_then(|c| coverage(c, run[i].id)) else {
        return Some(None);
    };
    let Some(sets) = u16_at(sub, 4) else { return Some(None) };
    if k >= sets as usize {
        return Some(None);
    }
    let Some(set) = u16_at(sub, 6 + 2 * k).and_then(|o| sub.get(o as usize..)) else { return Some(None) };
    let mut pos = [0usize; MAX_CONTEXT];
    for j in 0..u16_at(set, 0).unwrap_or(0) as usize {
        ctx.spend(1)?;
        let Some(lig) = u16_at(set, 2 + 2 * j).and_then(|o| set.get(o as usize..)) else { continue };
        let (Some(out), Some(n)) = (u16_at(lig, 0), u16_at(lig, 2)) else { continue };
        let n = n as usize;
        if n == 0 || n > MAX_CONTEXT {
            continue;
        }
        pos[0] = i;
        let mut ok = true;
        for m in 1..n {
            ctx.spend(1)?;
            match next(ctx, l, run, pos[m - 1]) {
                Some(p) if u16_at(lig, 4 + 2 * (m - 1)) == Some(run[p].id) => pos[m] = p,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        // The first component becomes the ligature, covering every cell of
        // the components; the others go (skipped glyphs between stay).
        let span: u32 = pos[..n].iter().map(|&p| run[p].span as u32).sum();
        run[i] = Glyph { id: out, cell: run[i].cell, span: span.min(u16::MAX as u32) as u16 };
        for &p in pos[1..n].iter().rev() {
            run.remove(p);
        }
        return Some(Some(i + 1));
    }
    Some(None)
}

/// A rule's glyphs: by glyph id, by class, or by coverage.
#[derive(Clone, Copy)]
enum Match<'a> {
    Glyphs(&'a [u8]),
    Classes(&'a [u8], &'a [u8]),
    Coverages(&'a [u8], &'a [u8]),
}

impl Match<'_> {
    /// Whether item `k` of the rule matches `glyph`.
    fn test(self, k: usize, glyph: u16) -> bool {
        match self {
            Match::Glyphs(t) => u16_at(t, 2 * k) == Some(glyph),
            Match::Classes(t, classes) => u16_at(t, 2 * k) == Some(class(classes, glyph)),
            Match::Coverages(t, base) => {
                u16_at(t, 2 * k).and_then(|o| base.get(o as usize..)).is_some_and(|c| coverage(c, glyph).is_some())
            }
        }
    }
}

/// Matches `n` input items from `i` (the first already tested by
/// coverage when `first_tested`), filling `pos`.
#[allow(clippy::too_many_arguments)]
fn match_input(
    ctx: &mut Ctx<'_>,
    l: &Lookup<'_>,
    run: &[Glyph],
    i: usize,
    n: usize,
    items: Match<'_>,
    first_tested: bool,
    pos: &mut [usize; MAX_CONTEXT],
) -> Option<bool> {
    if n == 0 || n > MAX_CONTEXT {
        return Some(false);
    }
    pos[0] = i;
    if !first_tested && !items.test(0, run[i].id) {
        return Some(false);
    }
    // Rule input arrays for formats 1 and 2 leave out the first item.
    let offset = usize::from(first_tested);
    for m in 1..n {
        ctx.spend(1)?;
        match next(ctx, l, run, pos[m - 1]) {
            Some(p) if items.test(m - offset, run[p].id) => pos[m] = p,
            _ => return Some(false),
        }
    }
    Some(true)
}

/// Matches `n` backtrack items before `i` (the closest first).
fn match_back(ctx: &mut Ctx<'_>, l: &Lookup<'_>, run: &[Glyph], i: usize, n: usize, items: Match<'_>) -> Option<bool> {
    let mut p = i;
    for k in 0..n.min(MAX_CONTEXT + 1) {
        ctx.spend(1)?;
        match prev(ctx, l, run, p) {
            Some(q) if items.test(k, run[q].id) => p = q,
            _ => return Some(false),
        }
    }
    Some(n <= MAX_CONTEXT)
}

/// Matches `n` lookahead items after `last`.
fn match_ahead(
    ctx: &mut Ctx<'_>,
    l: &Lookup<'_>,
    run: &[Glyph],
    last: usize,
    n: usize,
    items: Match<'_>,
) -> Option<bool> {
    let mut p = last;
    for k in 0..n.min(MAX_CONTEXT + 1) {
        ctx.spend(1)?;
        match next(ctx, l, run, p) {
            Some(q) if items.test(k, run[q].id) => p = q,
            _ => return Some(false),
        }
    }
    Some(n <= MAX_CONTEXT)
}

/// Applies a matched rule's nested lookups (`records`: `count` pairs of
/// sequence index and lookup index) at the matched positions; the position
/// after the input.
fn apply_records(
    ctx: &mut Ctx<'_>,
    run: &mut Vec<Glyph>,
    pos: &mut [usize; MAX_CONTEXT],
    n: usize,
    records: &[u8],
    count: usize,
    depth: usize,
) -> Option<usize> {
    let mut end = pos[n - 1] as isize + 1;
    if depth >= MAX_DEPTH {
        return Some(end as usize);
    }
    for r in 0..count.min(64) {
        let (Some(seq), Some(li)) = (u16_at(records, 4 * r), u16_at(records, 4 * r + 2)) else { break };
        let seq = seq as usize;
        if seq >= n {
            continue;
        }
        let p = pos[seq];
        if p >= run.len() {
            continue;
        }
        let Some(nested) = Lookup::get(ctx.list, li) else { continue };
        let before = run.len() as isize;
        apply(ctx, &nested, p, run, depth + 1)?;
        let delta = run.len() as isize - before;
        if delta != 0 {
            // A ligature or a multiple substitution moved what follows.
            for q in pos[seq + 1..n].iter_mut() {
                if *q > p {
                    *q = (*q as isize + delta).max(p as isize + 1) as usize;
                }
            }
            end += delta;
        }
    }
    Some(end.max(0) as usize)
}

fn context(
    ctx: &mut Ctx<'_>,
    l: &Lookup<'_>,
    sub: &[u8],
    i: usize,
    run: &mut Vec<Glyph>,
    depth: usize,
) -> Option<Option<usize>> {
    let mut pos = [0usize; MAX_CONTEXT];
    let g = run[i].id;
    match u16_at(sub, 0) {
        Some(1 | 2) => {
            let format = u16_at(sub, 0).unwrap_or(0);
            let Some(cov) = u16_at(sub, 2).and_then(|o| sub.get(o as usize..)) else { return Some(None) };
            let Some(k) = coverage(cov, g) else { return Some(None) };
            let classes = if format == 2 { u16_at(sub, 4).and_then(|o| sub.get(o as usize..)) } else { None };
            let (sets_at, k) = match classes {
                Some(c) => (6, class(c, g) as usize),
                None if format == 1 => (4, k),
                None => return Some(None),
            };
            if k >= u16_at(sub, sets_at).unwrap_or(0) as usize {
                return Some(None);
            }
            let Some(set) = u16_at(sub, sets_at + 2 + 2 * k).filter(|&o| o != 0).and_then(|o| sub.get(o as usize..))
            else {
                return Some(None);
            };
            for r in 0..u16_at(set, 0).unwrap_or(0) as usize {
                ctx.spend(1)?;
                let Some(rule) = u16_at(set, 2 + 2 * r).and_then(|o| set.get(o as usize..)) else { continue };
                let (Some(n), Some(count)) = (u16_at(rule, 0), u16_at(rule, 2)) else { continue };
                let n = n as usize;
                let Some(input) = rule.get(4..) else { continue };
                let items = match classes {
                    Some(c) => Match::Classes(input, c),
                    None => Match::Glyphs(input),
                };
                if match_input(ctx, l, run, i, n, items, true, &mut pos)? {
                    let Some(records) = rule.get(4 + 2 * (n - 1)..) else { continue };
                    return Some(Some(apply_records(ctx, run, &mut pos, n, records, count as usize, depth)?));
                }
            }
            Some(None)
        }
        Some(3) => {
            let (Some(n), Some(count)) = (u16_at(sub, 2), u16_at(sub, 4)) else { return Some(None) };
            let n = n as usize;
            let Some(covs) = sub.get(6..) else { return Some(None) };
            if !match_input(ctx, l, run, i, n, Match::Coverages(covs, sub), false, &mut pos)? {
                return Some(None);
            }
            let Some(records) = sub.get(6 + 2 * n..) else { return Some(None) };
            Some(Some(apply_records(ctx, run, &mut pos, n, records, count as usize, depth)?))
        }
        _ => Some(None),
    }
}

/// A chaining rule's parts: backtrack, input and lookahead (counts and
/// arrays), then the nested lookups' records.
struct ChainRule<'a> {
    nb: usize,
    back: &'a [u8],
    ni: usize,
    input: &'a [u8],
    na: usize,
    ahead: &'a [u8],
    count: usize,
    records: &'a [u8],
}

/// Reads a chaining rule at `t`; `first_implied`: the input array leaves
/// out the first glyph (formats 1 and 2; format 3 has a coverage for each).
fn chain_rule(t: &[u8], first_implied: bool) -> Option<ChainRule<'_>> {
    let nb = u16_at(t, 0)? as usize;
    let back = t.get(2..)?;
    let at = 2 + 2 * nb;
    let ni = u16_at(t, at)? as usize;
    let input = t.get(at + 2..)?;
    let at = at + 2 + 2 * if first_implied { ni.checked_sub(1)? } else { ni };
    let na = u16_at(t, at)? as usize;
    let ahead = t.get(at + 2..)?;
    let at = at + 2 + 2 * na;
    let count = u16_at(t, at)? as usize;
    Some(ChainRule { nb, back, ni, input, na, ahead, count, records: t.get(at + 2..)? })
}

fn chain(
    ctx: &mut Ctx<'_>,
    l: &Lookup<'_>,
    sub: &[u8],
    i: usize,
    run: &mut Vec<Glyph>,
    depth: usize,
) -> Option<Option<usize>> {
    let mut pos = [0usize; MAX_CONTEXT];
    let g = run[i].id;
    match u16_at(sub, 0) {
        Some(format @ (1 | 2)) => {
            let Some(cov) = u16_at(sub, 2).and_then(|o| sub.get(o as usize..)) else { return Some(None) };
            let Some(k) = coverage(cov, g) else { return Some(None) };
            let table = |at: usize| u16_at(sub, at).filter(|&o| o != 0).and_then(|o| sub.get(o as usize..));
            let (classes, sets_at, k) = if format == 2 {
                let c = [table(4), table(6), table(8)];
                let Some(input) = c[1] else { return Some(None) };
                (Some(c), 10, class(input, g) as usize)
            } else {
                (None, 4, k)
            };
            if k >= u16_at(sub, sets_at).unwrap_or(0) as usize {
                return Some(None);
            }
            let Some(set) = table(sets_at + 2 + 2 * k) else { return Some(None) };
            // A missing class table gives every glyph class 0.
            const EMPTY: &[u8] = &[0, 1, 0, 0, 0, 0];
            for r in 0..u16_at(set, 0).unwrap_or(0) as usize {
                ctx.spend(1)?;
                let Some(rule) = u16_at(set, 2 + 2 * r).and_then(|o| set.get(o as usize..)) else { continue };
                let Some(ChainRule { nb, back, ni, input, na, ahead, count, records }) = chain_rule(rule, true) else {
                    continue;
                };
                let m = |t, which: usize| match classes {
                    Some(c) => Match::Classes(t, c[which].unwrap_or(EMPTY)),
                    None => Match::Glyphs(t),
                };
                if match_input(ctx, l, run, i, ni, m(input, 1), true, &mut pos)?
                    && match_back(ctx, l, run, i, nb, m(back, 0))?
                    && match_ahead(ctx, l, run, pos[ni - 1], na, m(ahead, 2))?
                {
                    return Some(Some(apply_records(ctx, run, &mut pos, ni, records, count, depth)?));
                }
            }
            Some(None)
        }
        Some(3) => {
            let Some(ChainRule { nb, back, ni, input, na, ahead, count, records }) =
                sub.get(2..).and_then(|t| chain_rule(t, false))
            else {
                return Some(None);
            };
            let c = |t| Match::Coverages(t, sub);
            if match_input(ctx, l, run, i, ni, c(input), false, &mut pos)?
                && match_back(ctx, l, run, i, nb, c(back))?
                && match_ahead(ctx, l, run, pos[ni - 1], na, c(ahead))?
            {
                return Some(Some(apply_records(ctx, run, &mut pos, ni, records, count, depth)?));
            }
            Some(None)
        }
        _ => Some(None),
    }
}

/// What a cell of a shaped run draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shaped {
    /// Its own character, as without ligatures.
    Same,
    /// This glyph of the style's face.
    Glyph(u16),
    /// Nothing: a ligature drawn from an earlier cell covers it.
    Nothing,
}

/// The glyphs of a shaped run, one per cell (the run was `original`, a
/// glyph per cell): `None` if they do not map onto the cells they came from.
pub(crate) fn per_cell(run: &[Glyph], original: &[u16], out: &mut Vec<Shaped>) -> Option<()> {
    let cells = original.len();
    let mut slots: Vec<Shaped> = alloc::vec![Shaped::Same; cells];
    let mut next = 0usize; // the first cell not yet covered
    let mut i = 0;
    while i < run.len() {
        // A group: the glyphs that came from the same cells.
        let (cell, span) = (run[i].cell as usize, (run[i].span as usize).max(1));
        let mut j = i + 1;
        while j < run.len() && run[j].cell as usize == cell && run[j].span as usize == span {
            j += 1;
        }
        if cell != next || cell + span > cells {
            return None;
        }
        let n = j - i;
        if n == span {
            for (k, g) in run[i..j].iter().enumerate() {
                slots[cell + k] = Shaped::Glyph(g.id);
            }
        } else if n == 1 {
            slots[cell] = Shaped::Glyph(run[i].id);
            for s in &mut slots[cell + 1..cell + span] {
                *s = Shaped::Nothing;
            }
        } else {
            return None;
        }
        next = cell + span;
        i = j;
    }
    if next != cells {
        return None;
    }
    // A glyph that is the character's own is drawn as it was.
    for (s, &g) in slots.iter_mut().zip(original) {
        if *s == Shaped::Glyph(g) {
            *s = Shaped::Same;
        }
    }
    out.clear();
    out.extend_from_slice(&slots);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_admit_what_they_hold() {
        let mut d = Digest::default();
        d.add(7);
        d.add_range(1000, 1100);
        assert!(d.may(7) && d.may(1000) && d.may(1050) && d.may(1100));
        assert!(!Digest::default().may(7));
    }

    #[test]
    fn cells_map_one_to_one_merged_and_split_back() {
        let g = |id, cell, span| Glyph { id, cell, span };
        let mut out = Vec::new();
        // One per cell, the second changed.
        per_cell(&[g(1, 0, 1), g(9, 1, 1)], &[1, 2], &mut out).unwrap();
        assert_eq!(out, [Shaped::Same, Shaped::Glyph(9)]);
        // A ligature of three: drawn in the first cell.
        per_cell(&[g(5, 0, 3)], &[1, 2, 3], &mut out).unwrap();
        assert_eq!(out, [Shaped::Glyph(5), Shaped::Nothing, Shaped::Nothing]);
        // Merged then split back into as many (Monaspace).
        per_cell(&[g(8, 0, 2), g(6, 0, 2), g(3, 2, 1)], &[1, 2, 3], &mut out).unwrap();
        assert_eq!(out, [Shaped::Glyph(8), Shaped::Glyph(6), Shaped::Same]);
        // One character become three glyphs: no fit.
        assert!(per_cell(&[g(1, 0, 1), g(2, 0, 1), g(3, 0, 1)], &[1], &mut out).is_none());
    }
}
