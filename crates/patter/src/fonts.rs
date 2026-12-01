//! Which font files to use (`PLAN.md` 8.3): the configured ones, by path or
//! family name, else a built-in default per platform; then fallbacks.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use patter_font::discovery::{self, FontIndex};
use patter_font::{Fallback, FontConfig, FontData, LazyFace};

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
    pub fallback: Vec<Fallback>,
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

/// Built-in fallbacks (only those present are used), tried in order. Symbol
/// fonts come before the CJK ones (a CJK font's arrows and dingbats are
/// full-width designs, shrunk to fit one cell), CJK fonts before the
/// catch-alls (Arial Unicode, Unifont), whose CJK is plainer. Paths are
/// checked at start; families are looked up in the font index only when a
/// character first reaches them (`lazy_family`), so a macOS start never
/// reads the index.
fn default_fallback() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Apple Symbols.ttf",
            // Media symbols (⏺ ⏵ ⏸ ⏻: Claude Code's bullets) and much of
            // Miscellaneous Technical, which nothing else here has.
            "/System/Library/Fonts/Supplemental/STIXTwoMath.otf",
            "Symbols Nerd Font Mono",
            "Symbols Nerd Font",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        ]
    } else {
        &[
            "DejaVu Sans",
            "Noto Sans Symbols",
            "Noto Sans Symbols 2",
            "STIX Two Math",
            "Symbols Nerd Font",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "Droid Sans Fallback",
            "WenQuanYi Zen Hei",
            "Unifont",
        ]
    }
}

/// Built-in color emoji fonts: the first one installed is used (as the
/// last fallback: only emoji lookups reach it, or a character no other font
/// has).
fn default_emoji() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/System/Library/Fonts/Apple Color Emoji.ttc"]
    } else {
        &["Noto Color Emoji", "Twemoji", "JoyPixels"]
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

    /// A face of `family` with the style (file and face index), only if the
    /// style really matches (a missing bold is synthesized, not replaced by
    /// the regular).
    fn find(&mut self, family: &str, bold: bool, italic: bool) -> Option<(PathBuf, u32)> {
        exact(self.get().find(family, bold, italic), bold, italic)
    }

    fn family_exists(&mut self, family: &str) -> bool {
        self.get().entries.iter().any(|e| e.family.eq_ignore_ascii_case(family))
    }
}

/// The face found for a style, if it really has that style.
fn exact(e: Option<&discovery::Entry>, bold: bool, italic: bool) -> Option<(PathBuf, u32)> {
    let e = e?;
    ((e.weight >= 600) == bold && e.italic == italic).then(|| (e.path.clone(), e.index))
}

fn load(path: &Path, index: u32) -> Result<FontData, String> {
    let shown = || match index {
        0 => path.display().to_string(),
        i => format!("{} (face {i})", path.display()),
    };
    FontData::load_index(path, index).map_err(|e| format!("{}: {e}", shown()))
}

/// Resolves one face spec (path or family) for a style. A path means the
/// first face of the file.
fn resolve(spec: &str, bold: bool, italic: bool, idx: &mut Index) -> Result<(FontData, PathBuf), String> {
    if is_path(spec) {
        let p = expand(spec);
        return load(&p, 0).map(|f| (f, p));
    }
    match idx.find(spec, bold, italic) {
        Some((p, i)) => load(&p, i).map(|f| (f, p)),
        None if idx.family_exists(spec) => {
            Err(format!("font family \"{spec}\" has no {} face", style_name(bold, italic)))
        }
        None => Err(format!("font family \"{spec}\" not found (patter --list-fonts shows what is installed)")),
    }
}

/// A fallback face spec (path or family). A family of color bitmaps only
/// (Noto Color Emoji) has no face `resolve` would pick for text: its color
/// face is taken then.
fn resolve_fallback(spec: &str, idx: &mut Index) -> Result<(FontData, PathBuf), String> {
    resolve(spec, false, false, idx).or_else(|e| {
        let color = if is_path(spec) { None } else { idx.get().find_color(spec).map(|e| (e.path.clone(), e.index)) };
        let (p, i) = color.ok_or(e)?;
        load(&p, i).map(|f| (f, p))
    })
}

/// The styled face from the other faces of the regular face's own file (a
/// `.ttc` such as Menlo.ttc holds Regular, Bold, Italic and Bold Italic):
/// for a regular face given by path, which has no family to look up.
fn sibling(regular: &FontData, path: &Path, bold: bool, italic: bool) -> Option<FontData> {
    if FontData::collection_len(regular.file_bytes()) < 2 {
        return None;
    }
    let faces = discovery::read_file(path);
    let same = faces.iter().filter(|e| e.family == regular.family() && e.index != regular.index());
    let (p, i) = exact(discovery::best_style(same, bold, italic), bold, italic)?;
    load(&p, i).ok()
}

/// A fallback face read from `path` when first needed, once: every
/// [`patter_font::Fonts`] made (one per font size) shares what was loaded.
fn lazy(path: PathBuf, index: u32, color: bool) -> Fallback {
    let once = Arc::new(OnceLock::new());
    let face = LazyFace::new(move || {
        once.get_or_init(|| load(&path, index).map_err(|e| eprintln!("patter: fallback font: {e}")).ok()).clone()
    });
    Fallback::Lazy(face.with_color(color))
}

/// A fallback face of `family` (a color face if `color`), looked up in the
/// font index and read when first needed; nothing if it is not installed.
fn lazy_family(family: &'static str, index: Arc<OnceLock<FontIndex>>, color: bool) -> Fallback {
    let once = Arc::new(OnceLock::new());
    let face = LazyFace::new(move || {
        once.get_or_init(|| {
            let idx = index.get_or_init(|| {
                FontIndex::load_or_scan(&discovery::default_dirs(), discovery::default_cache_path().as_deref())
            });
            let (p, i) = if color {
                idx.find_color(family).map(|e| (e.path.clone(), e.index))
            } else {
                exact(idx.find(family, false, false), false, false)
            }?;
            load(&p, i).map_err(|e| eprintln!("patter: fallback font: {e}")).ok()
        })
        .clone()
    });
    Fallback::Lazy(face.with_color(color))
}

/// The regular face must be able to draw text.
fn usable(f: FontData, path: &Path) -> Result<FontData, String> {
    if f.has_outlines() {
        Ok(f)
    } else {
        Err(format!("{}: a font of colour bitmaps only (emoji), which cannot be the main font", path.display()))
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
            let f = usable(f, &p)?;
            let family = if is_path(spec) { None } else { Some(spec.clone()) };
            (f, p, family)
        }
        None => {
            let mut tried = Vec::new();
            let mut found = None;
            for spec in default_regular() {
                match resolve(spec, false, false, &mut idx).and_then(|(f, p)| Ok((usable(f, &p)?, p))) {
                    Ok((f, p)) => {
                        found = Some((f, p, (!is_path(spec)).then(|| spec.to_string())));
                        break;
                    }
                    Err(e) => tried.push(e),
                }
            }
            if found.is_none() {
                // Any monospaced family discovery found.
                let any = idx.get().entries.iter().find(|e| e.fixed_pitch && e.outlines && e.weight < 600 && !e.italic);
                if let Some(e) = any.cloned() {
                    match load(&e.path, e.index) {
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
            (None, Some(fam)) => Ok(idx.find(fam, bold, italic).and_then(|(p, i)| load(&p, i).ok())),
            (None, None) => Ok(sibling(&regular, &regular_path, bold, italic)),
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
    // The configured fallbacks are loaded now (a mistake shows at start);
    // the built-in ones when a character first needs them.
    for spec in &cfg.fallback_fonts {
        match resolve_fallback(spec, &mut idx) {
            Ok((f, _)) => fallback.push(f.into()),
            Err(e) => eprintln!("patter: fallback font: {e}"),
        }
    }
    // The index, shared by the lazy family lookups (the one read already, if
    // a family name was used above).
    let shared = Arc::new(OnceLock::new());
    if let Some(i) = idx.idx.take() {
        let _ = shared.set(i);
    }
    let defaults = default_fallback().iter().map(|s| (s, false)).chain(default_emoji().iter().map(|s| (s, true)));
    for (spec, color) in defaults {
        if !is_path(spec) {
            fallback.push(lazy_family(spec, shared.clone(), color));
        } else if expand(spec).is_file() {
            fallback.push(lazy(expand(spec), 0, color));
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
        let notes = match (e.fixed_pitch, e.outlines, e.color) {
            (_, false, _) => "  (colour bitmaps only)",
            (true, _, false) => "  (monospaced)",
            (true, _, true) => "  (monospaced, colour)",
            (false, _, true) => "  (colour)",
            (false, _, false) => "",
        };
        let face = if e.index > 0 { format!(" (face {})", e.index) } else { String::new() };
        s.push_str(&format!("{} {}{}\n    {}{}\n", e.family, e.style, notes, e.path.display(), face));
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

    include!("../../../tests/fonts/ttc.rs");

    /// A regular face given by the path of a collection (Menlo.ttc, the
    /// macOS default) takes its bold from the same file (T-3: it used to be
    /// synthesized). No scan: a path needs no index.
    #[test]
    fn a_collection_path_gets_its_own_styled_faces() {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
        let read = |n: &str| std::fs::read(fonts.join(n)).unwrap();
        let dir = std::env::temp_dir().join(format!("patter-ttc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ttc = dir.join("Mono.ttc");
        std::fs::write(&ttc, make_ttc(&[&read("DejaVuSansMono.ttf"), &read("DejaVuSansMono-Bold.ttf")])).unwrap();
        let set = load_set(&Config { font: Some(ttc.display().to_string()), ..Config::default() }, None).unwrap();
        assert_eq!((set.regular.style(), set.regular.index()), ("Book", 0));
        let bold = set.bold.expect("the collection's bold face");
        assert_eq!((bold.style(), bold.index()), ("Bold", 1));
        assert!(set.italic.is_none() && set.bold_italic.is_none(), "no such faces: synthesized");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An emoji font (colour bitmaps, no outlines) cannot be the main font:
    /// a clear error, not an empty screen.
    #[test]
    fn a_bitmap_only_main_font_is_refused() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts/TFTestEmojiCBDT.ttf");
        let err = load_set(&Config { font: Some(path.display().to_string()), ..Config::default() }, None);
        assert!(err.err().is_some_and(|e| e.contains("colour bitmaps only")));
    }

    /// A family of color bitmaps only named in `fallback_fonts` is used
    /// (it was refused: "has no regular face").
    #[test]
    fn a_bitmap_emoji_family_as_a_configured_fallback() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
        let mut idx = Index { idx: Some(FontIndex::scan(&[dir])) };
        let (f, _) = resolve_fallback("TF Test Emoji CBDT", &mut idx).unwrap();
        assert!(f.has_color_glyphs() && !f.has_outlines());
        assert!(resolve_fallback("No Such Family", &mut idx).is_err());
    }

    /// ⏺ (Claude Code's bullet) and the other media symbols come from a
    /// built-in fallback on macOS: Menlo, Apple Symbols and the CJK fonts
    /// lack them, and Apple Color Emoji only has them as emoji, so ⏺ was a
    /// missing-glyph box (Steve, 2026-12-01).
    #[test]
    fn macos_fallbacks_have_the_media_symbols() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let fonts: Vec<FontData> =
            default_fallback().iter().filter(|s| is_path(s)).filter_map(|p| FontData::load(p).ok()).collect();
        for c in ['\u{23FA}', '\u{23F5}', '\u{23F8}', '\u{23FB}'] {
            assert!(fonts.iter().any(|f| f.can_draw(c)), "no built-in fallback draws {c:?}");
        }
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
