//! Which font files to use (`PLAN.md` 8.3): the configured ones, by path or
//! family name, else a built-in default per platform; then fallbacks.

use std::path::{Path, PathBuf};

use patter_font::discovery::{self, FontIndex};
use patter_font::{FontConfig, FontData};

use crate::config::Config;

/// The faces patter will use, loaded.
pub struct FontSet {
    /// Regular.
    pub regular: FontData,
    /// Bold (else synthesized).
    pub bold: Option<FontData>,
    /// Italic (else synthesized).
    pub italic: Option<FontData>,
    /// Bold italic (else synthesized from bold or regular).
    pub bold_italic: Option<FontData>,
    /// Fallbacks in order.
    pub fallback: Vec<FontData>,
    /// Where the regular face came from (for messages).
    pub regular_path: PathBuf,
}

impl FontSet {
    /// The `patter-font` configuration at `size_px`.
    pub fn config(&self, size_px: f32, cfg: &Config) -> FontConfig {
        let mut fc = FontConfig::new(self.regular.clone(), size_px);
        fc.bold = self.bold.clone();
        fc.italic = self.italic.clone();
        fc.bold_italic = self.bold_italic.clone();
        fc.fallback = self.fallback.clone();
        fc.line_height = cfg.line_height;
        fc.cell_width_adjust = cfg.cell_width_adjust;
        fc
    }
}

/// Built-in regular faces, tried in order.
fn default_regular() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/System/Library/Fonts/Menlo.ttc", "Menlo", "/System/Library/Fonts/Monaco.ttf"]
    } else {
        &["DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono", "Ubuntu Mono", "Hack", "Source Code Pro"]
    }
}

/// Built-in fallbacks (only those present are used). TrueType only until
/// CFF is supported (tf-updates.md T-4): so no PingFang or Noto CJK yet.
fn default_fallback() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/System/Library/Fonts/Supplemental/Arial Unicode.ttf", "/System/Library/Fonts/Apple Symbols.ttf"]
    } else {
        &[
            "DejaVu Sans",
            "Noto Sans Symbols",
            "Noto Sans Symbols 2",
            "Symbols Nerd Font",
            "Droid Sans Fallback",
            "WenQuanYi Zen Hei",
            "Unifont",
        ]
    }
}

fn is_path(spec: &str) -> bool {
    spec.contains('/') || [".ttf", ".ttc", ".otf"].iter().any(|e| spec.to_ascii_lowercase().ends_with(e))
}

fn expand(spec: &str) -> PathBuf {
    match spec.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest),
        None => PathBuf::from(spec),
    }
}

/// The font index, built on first use.
struct Index {
    idx: Option<FontIndex>,
}

impl Index {
    fn get(&mut self) -> &FontIndex {
        self.idx.get_or_insert_with(|| {
            FontIndex::load_or_scan(&discovery::default_dirs(), discovery::default_cache_path().as_deref())
        })
    }

    /// A face of `family` with the style, only if the style really matches
    /// (a missing bold is synthesized, not replaced by the regular).
    fn find(&mut self, family: &str, bold: bool, italic: bool) -> Option<PathBuf> {
        let e = self.get().find(family, bold, italic)?;
        let ok = (e.weight >= 600) == bold && e.italic == italic;
        ok.then(|| e.path.clone())
    }

    fn family_exists(&mut self, family: &str) -> Option<Option<String>> {
        let entries = &self.get().entries;
        let all: Vec<_> = entries.iter().filter(|e| e.family.eq_ignore_ascii_case(family)).collect();
        if all.is_empty() {
            return None;
        }
        // Only CFF faces: say so.
        Some(all.iter().all(|e| e.cff).then(|| family.to_string()))
    }
}

fn load(path: &Path) -> Result<FontData, String> {
    FontData::load(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Resolves one face spec (path or family) for a style.
fn resolve(spec: &str, bold: bool, italic: bool, idx: &mut Index) -> Result<(FontData, PathBuf), String> {
    if is_path(spec) {
        let p = expand(spec);
        return load(&p).map(|f| (f, p));
    }
    match idx.find(spec, bold, italic) {
        Some(p) => load(&p).map(|f| (f, p)),
        None => match idx.family_exists(spec) {
            Some(Some(_)) => Err(format!(
                "font family \"{spec}\" has only PostScript (CFF, .otf) files, which patter cannot read yet; use a TrueType (.ttf) build"
            )),
            Some(None) => Err(format!("font family \"{spec}\" has no {} face", style_name(bold, italic))),
            None => Err(format!("font family \"{spec}\" not found (patter --list-fonts shows what is installed)")),
        },
    }
}

fn style_name(bold: bool, italic: bool) -> &'static str {
    match (bold, italic) {
        (false, false) => "regular",
        (true, false) => "bold",
        (false, true) => "italic",
        (true, true) => "bold italic",
    }
}

/// Picks and loads the faces. `font` overrides `cfg.font` (the `-f` flag).
/// Problems with optional faces are printed and skipped; no usable regular
/// face is an error listing what was tried.
pub fn load_set(cfg: &Config, font: Option<&str>) -> Result<FontSet, String> {
    let mut idx = Index { idx: None };
    let main = font.map(str::to_string).or_else(|| cfg.font.clone());
    let (regular, regular_path, family) = match &main {
        Some(spec) => {
            let (f, p) = resolve(spec, false, false, &mut idx)?;
            let family = if is_path(spec) { None } else { Some(spec.clone()) };
            (f, p, family)
        }
        None => {
            let mut tried = Vec::new();
            let mut found = None;
            for spec in default_regular() {
                match resolve(spec, false, false, &mut idx) {
                    Ok((f, p)) => {
                        found = Some((f, p, (!is_path(spec)).then(|| spec.to_string())));
                        break;
                    }
                    Err(e) => tried.push(e),
                }
            }
            if found.is_none() {
                // Any monospaced TrueType family discovery found.
                let any = idx.get().entries.iter().find(|e| e.fixed_pitch && !e.cff && e.weight < 600 && !e.italic);
                if let Some(e) = any.cloned() {
                    match load(&e.path) {
                        Ok(f) => found = Some((f, e.path.clone(), Some(e.family.clone()))),
                        Err(err) => tried.push(err),
                    }
                }
            }
            found.ok_or_else(|| {
                format!(
                    "no usable font found; tried:\n  {}\nset `font` in the configuration file or use -f",
                    tried.join("\n  ")
                )
            })?
        }
    };

    let mut optional = |spec: &Option<String>, bold: bool, italic: bool| -> Option<FontData> {
        let r = match (spec, &family) {
            (Some(s), _) => resolve(s, bold, italic, &mut idx).map(|(f, _)| Some(f)),
            (None, Some(fam)) => Ok(idx.find(fam, bold, italic).and_then(|p| load(&p).ok())),
            (None, None) => Ok(None),
        };
        r.unwrap_or_else(|e| {
            eprintln!("patter: {e}; using a synthesized {} face", style_name(bold, italic));
            None
        })
    };
    let bold = optional(&cfg.bold_font, true, false);
    let italic = optional(&cfg.italic_font, false, true);
    let bold_italic = optional(&cfg.bold_italic_font, true, true);

    let mut fallback = Vec::new();
    for spec in &cfg.fallback_fonts {
        match resolve(spec, false, false, &mut idx) {
            Ok((f, _)) => fallback.push(f),
            Err(e) => eprintln!("patter: fallback font: {e}"),
        }
    }
    for spec in default_fallback() {
        let r = if is_path(spec) {
            let p = expand(spec);
            if !p.is_file() {
                continue;
            }
            load(&p)
        } else {
            match idx.find(spec, false, false) {
                Some(p) => load(&p),
                None => continue,
            }
        };
        match r {
            Ok(f) => fallback.push(f),
            Err(e) => eprintln!("patter: fallback font: {e}"),
        }
    }
    Ok(FontSet { regular, bold, italic, bold_italic, fallback, regular_path })
}

/// `patter --list-fonts`.
pub fn list() -> String {
    let idx = FontIndex::load_or_scan(&discovery::default_dirs(), discovery::default_cache_path().as_deref());
    let mut entries: Vec<_> = idx.entries.clone();
    entries.sort_by(|a, b| {
        (!a.fixed_pitch, &a.family, a.weight, a.italic).cmp(&(!b.fixed_pitch, &b.family, b.weight, b.italic))
    });
    let mut s = String::new();
    for e in entries {
        let notes = match (e.fixed_pitch, e.cff) {
            (_, true) => "  (CFF: not usable yet)",
            (true, false) => "  (monospaced)",
            (false, false) => "",
        };
        s.push_str(&format!("{} {}{}\n    {}\n", e.family, e.style, notes, e.path.display()));
    }
    s
}

/// Pixel size for a point size (decision D-41): points are logical pixels
/// on macOS (as in every Mac app), 96/72 of a logical pixel elsewhere.
pub fn pixel_size(points: f32, dpi_scale: f32) -> f32 {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 { dpi_scale } else { 1.0 };
    let per_point = if cfg!(target_os = "macos") { 1.0 } else { 96.0 / 72.0 };
    (points * per_point * scale).clamp(4.0, 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_families() {
        assert!(is_path("~/fonts/x.ttf"));
        assert!(is_path("Iosevka.TTC"));
        assert!(!is_path("DejaVu Sans Mono"));
    }

    #[test]
    fn a_path_in_the_config_loads_without_a_scan() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
        let cfg = Config {
            font: Some(dir.join("DejaVuSansMono.ttf").display().to_string()),
            bold_font: Some(dir.join("DejaVuSansMono-Bold.ttf").display().to_string()),
            italic_font: Some(dir.join("missing.ttf").display().to_string()),
            ..Config::default()
        };
        let set = load_set(&cfg, None).unwrap();
        assert_eq!(set.regular.family(), "DejaVu Sans Mono");
        assert!(set.bold.is_some());
        assert!(set.italic.is_none(), "a missing optional face is synthesized");
        let err = load_set(&Config { font: Some("/nonexistent/x.ttf".into()), ..Config::default() }, None);
        assert!(err.is_err());
    }

    #[test]
    fn pixel_sizes() {
        if cfg!(target_os = "macos") {
            assert_eq!(pixel_size(13.0, 2.0), 26.0);
        } else {
            assert_eq!(pixel_size(12.0, 1.0), 16.0);
        }
        assert_eq!(pixel_size(12.0, f32::NAN), pixel_size(12.0, 1.0));
    }
}
