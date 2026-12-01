//! Finding fonts by family name without fontconfig (`PLAN.md` 8.3): scan the
//! standard font directories, read only the `name`, `OS/2` and `post` tables
//! of each `.ttf`/`.ttc`, and keep the result in a small index file that is
//! rebuilt when a directory changes.

use std::format;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::string::{String, ToString};
use std::time::UNIX_EPOCH;
use std::vec::Vec;

use crate::sfnt;

/// One font in the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The file.
    pub path: PathBuf,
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
    /// PostScript outlines (not usable yet, listed so errors can say so).
    pub cff: bool,
}

/// The font directories of this platform, most specific first.
pub fn default_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        if let Some(h) = &home {
            dirs.push(h.join("Library/Fonts"));
        }
        dirs.extend(
            ["/Library/Fonts", "/System/Library/Fonts", "/System/Library/Fonts/Supplemental"].map(PathBuf::from),
        );
    } else {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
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
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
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
const MAGIC: &str = "patter-fonts 3";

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
        idx.entries.sort_by(|a, b| a.path.cmp(&b.path));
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
            if matches!(ext.as_deref(), Some("ttf" | "ttc" | "otf"))
                && let Some(e) = read_entry(&p)
            {
                self.entries.push(e);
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
    /// the weight and slant. Monospaced fonts first; CFF fonts never.
    pub fn find(&self, family: &str, bold: bool, italic: bool) -> Option<&Entry> {
        let want_weight: i32 = if bold { 700 } else { 400 };
        self.entries.iter().filter(|e| e.family.eq_ignore_ascii_case(family) && !e.cff).min_by_key(|e| {
            (!e.fixed_pitch as i32 * 10_000)
                + ((e.italic != italic) as i32 * 1000)
                + (e.weight as i32 - want_weight).abs()
        })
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
                "F\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                e.weight,
                e.italic as u8,
                e.fixed_pitch as u8,
                e.cff as u8,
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
                ["F", w, i, fp, cff, family, style, p] => idx.entries.push(Entry {
                    path: PathBuf::from(p),
                    family: family.to_string(),
                    style: style.to_string(),
                    weight: w.parse().ok()?,
                    italic: *i == "1",
                    fixed_pitch: *fp == "1",
                    cff: *cff == "1",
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

/// Reads the descriptive tables of the first font in a file. Only the start
/// of the file and the tables are read in practice; the whole file is read
/// for simplicity (font files are small next to the scan's other costs).
fn read_entry(path: &Path) -> Option<Entry> {
    let data = fs::read(path).ok()?;
    let base = *sfnt::font_offsets(&data).first()?;
    let cff = data.get(base..base.saturating_add(4)) == Some(b"OTTO");
    let (family, style) = sfnt::names(&data, base)?;
    let os2 = sfnt::os2(&data, base);
    let mac = sfnt::mac_style(&data, base).unwrap_or(0);
    let lower = style.to_ascii_lowercase();
    Some(Entry {
        path: path.to_path_buf(),
        family,
        weight: os2.map_or(if mac & 1 != 0 { 700 } else { 400 }, |o| o.weight),
        italic: os2.is_some_and(|o| o.italic())
            || mac & 2 != 0
            || lower.contains("italic")
            || lower.contains("oblique"),
        fixed_pitch: sfnt::post(&data, base).is_some_and(|p| p.is_fixed_pitch),
        cff,
        style,
    })
}
