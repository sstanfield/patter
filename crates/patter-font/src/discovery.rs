//! Finding fonts by family name without fontconfig (`PLAN.md` 8.3): scan the
//! standard font directories, read the `name`, `OS/2` and `post` tables of
//! every face of each `.ttf`/`.otf`/`.ttc`, and keep the result in a small
//! index file that is rebuilt when a directory changes.

use std::format;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::string::{String, ToString};
use std::time::UNIX_EPOCH;
use std::vec::Vec;

use crate::FontData;

/// One font in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The file.
    pub path: PathBuf,
    /// The face in the file (0 unless it is a `.ttc` collection).
    pub index: u32,
    /// Family name.
    pub family: String,
    /// Style name ("Regular", "Bold Italic", ...).
    pub style: String,
    /// usWeightClass (400 regular, 700 bold).
    pub weight: u16,
    /// Italic or oblique.
    pub italic: bool,
    /// Monospaced (`post.isFixedPitch`).
    pub fixed_pitch: bool,
    /// Outlines (TrueType or CFF): false for a font of color bitmaps only,
    /// which cannot draw text.
    pub outlines: bool,
    /// Color glyphs (`sbix`, `CBDT`, `COLR`).
    pub color: bool,
}

/// The font directories of this platform, most specific first.
pub fn default_dirs() -> Vec<PathBuf> {
    dirs_from(absolute(std::env::var_os("HOME")), absolute(std::env::var_os("XDG_DATA_HOME")))
}

/// A directory from an environment variable, if absolute (the XDG base
/// directory specification ignores a relative one; an empty or relative
/// `HOME` would name a place under the working directory).
fn absolute(v: Option<std::ffi::OsString>) -> Option<PathBuf> {
    v.map(PathBuf::from).filter(|p| p.is_absolute())
}

fn dirs_from(home: Option<PathBuf>, xdg_data: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        if let Some(h) = &home {
            dirs.push(h.join("Library/Fonts"));
        }
        dirs.extend(
            ["/Library/Fonts", "/System/Library/Fonts", "/System/Library/Fonts/Supplemental"].map(PathBuf::from),
        );
    } else {
        let data_home = xdg_data.or_else(|| home.as_ref().map(|h| h.join(".local/share")));
        if let Some(d) = data_home {
            dirs.push(d.join("fonts"));
        }
        if let Some(h) = &home {
            dirs.push(h.join(".fonts"));
        }
        dirs.extend(["/usr/local/share/fonts", "/usr/share/fonts"].map(PathBuf::from));
    }
    dirs
}

/// The default index file: `$XDG_CACHE_HOME/patter/fonts.idx` (or `~/.cache`).
pub fn default_cache_path() -> Option<PathBuf> {
    cache_from(absolute(std::env::var_os("XDG_CACHE_HOME")), absolute(std::env::var_os("HOME")))
}

fn cache_from(xdg_cache: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = xdg_cache.or_else(|| home.map(|h| h.join(".cache")))?;
    Some(base.join("patter/fonts.idx"))
}

/// The fonts found in a set of directories.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontIndex {
    /// The fonts.
    pub entries: Vec<Entry>,
    /// The directories asked for.
    roots: Vec<PathBuf>,
    /// The directories scanned (recursively) with their modification times.
    dirs: Vec<(PathBuf, u64)>,
    /// When the scan started (seconds since the epoch).
    scanned: u64,
}

const MAX_DEPTH: usize = 6;
/// The index file's first line. A new number makes every saved index stale
/// (5: names in English before other languages, Turbo Ferret's deviation
/// 77: an index of 4 has Al Tarikh and others under their Arabic names).
const MAGIC: &str = "patter-fonts 5";

fn mtime(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

impl FontIndex {
    /// Scans `dirs` recursively.
    pub fn scan(dirs: &[PathBuf]) -> FontIndex {
        let scanned = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut idx = FontIndex { roots: dirs.to_vec(), scanned, ..FontIndex::default() };
        // Directories already scanned (canonical): roots may overlap (macOS
        // lists a subdirectory of another root) and links may point back.
        let mut seen = std::collections::HashSet::new();
        for d in dirs {
            idx.scan_dir(d, 0, &mut seen);
        }
        idx.entries.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
        idx
    }

    fn scan_dir(&mut self, dir: &Path, depth: usize, seen: &mut std::collections::HashSet<PathBuf>) {
        if !seen.insert(fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())) {
            return;
        }
        // Recorded even if missing or unreadable (mtime 0): creating it later
        // changes its mtime, so the index notices and rescans.
        self.dirs.push((dir.to_path_buf(), mtime(dir)));
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut items: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        // Files, then real directories, then links to directories: a font
        // reachable both ways is recorded under its real path.
        items.sort_by_key(|p| (p.is_dir(), p.is_symlink(), p.clone()));
        for p in items {
            if p.is_dir() {
                if depth < MAX_DEPTH {
                    self.scan_dir(&p, depth + 1, seen);
                }
                continue;
            }
            let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
            if matches!(ext.as_deref(), Some("ttf" | "ttc" | "otf")) {
                self.entries.extend(read_file(&p));
            }
        }
    }

    /// The index from `cache` if it is still current for `dirs`, else a fresh
    /// scan (written back to `cache`, best effort).
    pub fn load_or_scan(dirs: &[PathBuf], cache: Option<&Path>) -> FontIndex {
        if let Some(c) = cache
            && let Some(idx) = Self::read(c)
        {
            // Fresh if the same directories were asked for, none changed, and
            // none changed in the second of the scan (mtimes are in seconds,
            // so a font added then would be missed).
            let fresh = idx.dirs.iter().all(|(p, t)| {
                let now = mtime(p);
                now == *t && now < idx.scanned
            });
            if idx.roots == dirs && fresh {
                return idx;
            }
        }
        let idx = Self::scan(dirs);
        if let Some(c) = cache {
            let _ = idx.write(c);
        }
        idx
    }

    /// Finds a face: the family (case-insensitive), then the best match for
    /// the weight and slant. Monospaced fonts first; fonts without outlines
    /// (color bitmaps only) never.
    pub fn find(&self, family: &str, bold: bool, italic: bool) -> Option<&Entry> {
        best_style(self.entries.iter().filter(|e| e.family.eq_ignore_ascii_case(family)), bold, italic)
    }

    /// Finds a color (emoji) face of `family`, outlines or not.
    pub fn find_color(&self, family: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.color && e.family.eq_ignore_ascii_case(family))
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Paths are stored as text; one the format cannot hold (not UTF-8,
        // or with a tab or newline) means no index file: scan every time.
        let text = |p: &Path| p.to_str().filter(|s| !s.contains(['\t', '\n'])).map(str::to_string);
        let unrepresentable = || io::Error::new(io::ErrorKind::InvalidData, "path not representable in the index");
        let mut s = String::from(MAGIC);
        s.push('\n');
        s.push_str(&format!("T\t{}\n", self.scanned));
        for r in &self.roots {
            s.push_str(&format!("R\t{}\n", text(r).ok_or_else(unrepresentable)?));
        }
        for (d, t) in &self.dirs {
            s.push_str(&format!("D\t{t}\t{}\n", text(d).ok_or_else(unrepresentable)?));
        }
        for e in &self.entries {
            s.push_str(&format!(
                "F\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                e.weight,
                e.italic as u8,
                e.fixed_pitch as u8,
                e.outlines as u8,
                e.color as u8,
                e.index,
                clean(&e.family),
                clean(&e.style),
                text(&e.path).ok_or_else(unrepresentable)?
            ));
        }
        // One temporary file per process: two patters writing the index at
        // once must not rename each other's half-written file into place.
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, s)?;
        fs::rename(tmp, path)
    }

    fn read(path: &Path) -> Option<FontIndex> {
        let s = fs::read_to_string(path).ok()?;
        let mut lines = s.lines();
        if lines.next()? != MAGIC {
            return None;
        }
        let mut idx = FontIndex::default();
        for line in lines {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["T", t] => idx.scanned = t.parse().ok()?,
                ["R", p] => idx.roots.push(PathBuf::from(p)),
                ["D", t, p] => idx.dirs.push((PathBuf::from(p), t.parse().ok()?)),
                ["F", w, i, fp, outlines, color, index, family, style, p] => idx.entries.push(Entry {
                    path: PathBuf::from(p),
                    index: index.parse().ok()?,
                    family: family.to_string(),
                    style: style.to_string(),
                    weight: w.parse().ok()?,
                    italic: *i == "1",
                    fixed_pitch: *fp == "1",
                    outlines: *outlines == "1",
                    color: *color == "1",
                }),
                _ => return None,
            }
        }
        Some(idx)
    }
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\n' { ' ' } else { c }).collect()
}

/// The best face among `faces` for a style: monospaced first, then the slant,
/// then the weight closest to 400 (or 700 for bold). Faces without outlines
/// never.
pub fn best_style<'a>(faces: impl Iterator<Item = &'a Entry>, bold: bool, italic: bool) -> Option<&'a Entry> {
    let want_weight: i32 = if bold { 700 } else { 400 };
    faces.filter(|e| e.outlines).min_by_key(|e| {
        (!e.fixed_pitch as i32 * 10_000) + ((e.italic != italic) as i32 * 1000) + (e.weight as i32 - want_weight).abs()
    })
}

/// Font files larger than this are not read (the largest known, Apple's
/// emoji collection, is under 200 MB).
const MAX_FONT_FILE: u64 = 1 << 30;

/// The faces of a font file, one entry each (several for a `.ttc`); none if
/// it is not a font. Faces that do not parse are left out.
pub fn read_file(path: &Path) -> Vec<Entry> {
    // Only regular files of a sane size: reading a FIFO named like a font
    // blocks for ever, and a link to a device reads until memory runs out
    // (the scan runs on the main thread).
    if !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FONT_FILE) {
        return Vec::new();
    }
    // Mapped, not read (D-139): parsing a face reads its tables' pages, not
    // the file (a scan read every file whole, 440 MB at its peak on
    // macOS), and every face of a collection shares the one mapping. At
    // most 256 faces.
    let Ok(data) = FontData::map(path) else { return Vec::new() };
    let n = FontData::collection_len((*data).as_ref()).min(256);
    let mut entries = Vec::new();
    for i in 0..n {
        let Ok(f) = FontData::parse_shared(data.clone(), i as u32) else { continue };
        entries.push(Entry {
            path: path.to_path_buf(),
            index: i as u32,
            family: f.family().to_string(),
            style: f.style().to_string(),
            weight: f.weight(),
            italic: f.is_italic(),
            fixed_pitch: f.is_fixed_pitch(),
            outlines: f.has_outlines(),
            color: f.has_color_glyphs(),
        });
    }
    // Nameless faces cannot be found by family.
    entries.retain(|e| !e.family.is_empty());
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A relative `XDG_CACHE_HOME` wrote the font index under the working
    /// directory, an empty `HOME` too (the fourth review's Later list, by
    /// the same token as the configuration file's).
    #[test]
    fn only_absolute_directories_are_used() {
        let a = |s: &str| absolute(Some(std::ffi::OsString::from(s)));
        assert_eq!(cache_from(a("rel"), a("/h")), Some(PathBuf::from("/h/.cache/patter/fonts.idx")));
        assert_eq!(cache_from(a("/c"), a("/h")), Some(PathBuf::from("/c/patter/fonts.idx")));
        assert_eq!(cache_from(None, a("")), None);
        let dirs = dirs_from(a(""), a("rel"));
        assert!(dirs.iter().all(|d| d.is_absolute()), "{dirs:?}");
    }
}
