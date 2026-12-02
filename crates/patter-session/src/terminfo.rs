//! `TERM` (`PLAN.md` 6.8, decision D-5): `patter` when its terminfo entry is
//! installed where the child's ncurses will look, else `xterm-256color`.

use std::path::{Path, PathBuf};

/// The bundled entry.
pub const SOURCE: &str = include_str!("../../../terminfo/patter.terminfo");

/// The directories ncurses searches, in its order: `$TERMINFO`,
/// `~/.terminfo`, `$TERMINFO_DIRS` (an empty element means the system
/// default), then the usual system directories.
fn search_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(t) = env("TERMINFO").filter(|t| !t.is_empty()) {
        v.push(PathBuf::from(t));
    }
    if let Some(h) = env("HOME").filter(|h| !h.is_empty()) {
        v.push(Path::new(&h).join(".terminfo"));
    }
    if let Some(dirs) = env("TERMINFO_DIRS") {
        v.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    }
    for d in ["/etc/terminfo", "/lib/terminfo", "/usr/share/terminfo", "/usr/lib/terminfo", "/usr/local/share/terminfo"]
    {
        v.push(PathBuf::from(d));
    }
    v
}

/// True if a compiled `name` entry is in `dir` (both layouts: `p/patter`
/// and macOS's hexadecimal `70/patter`).
fn has_entry(dir: &Path, name: &str) -> bool {
    let Some(first) = name.bytes().next() else { return false };
    dir.join(&name[..1]).join(name).is_file() || dir.join(format!("{first:02x}")).join(name).is_file()
}

/// The `TERM` for the child.
pub fn detect() -> &'static str {
    let env = |k: &str| std::env::var(k).ok();
    if search_dirs(&env).iter().any(|d| has_entry(d, "patter")) { "patter" } else { patter_pty::DEFAULT_TERM }
}

/// `patter --install-terminfo`: `tic -x -o ~/.terminfo` on the bundled entry.
pub fn install() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let dest = PathBuf::from(home).join(".terminfo");
    // The source goes next to the result, in the user's own directory (not
    // a guessable name in a shared /tmp).
    std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let src = dest.join(format!(".patter-{}.terminfo", std::process::id()));
    std::fs::write(&src, SOURCE).map_err(|e| format!("{}: {e}", src.display()))?;
    let out = std::process::Command::new("tic").arg("-x").arg("-o").arg(&dest).arg(&src).output();
    let _ = std::fs::remove_file(&src);
    let out = out.map_err(|e| format!("cannot run tic (is ncurses installed?): {e}"))?;
    if !out.status.success() {
        return Err(format!("tic failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if !has_entry(&dest, "patter") {
        return Err(format!("tic succeeded but no entry appeared in {}", dest.display()));
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_order_and_layouts() {
        let env = |k: &str| match k {
            "TERMINFO" => Some("/t".to_string()),
            "HOME" => Some("/home/u".to_string()),
            "TERMINFO_DIRS" => Some("/a::/b".to_string()),
            _ => None,
        };
        let d = search_dirs(&env);
        assert_eq!(&d[..4], [PathBuf::from("/t"), "/home/u/.terminfo".into(), "/a".into(), "/b".into()]);

        let tmp = std::env::temp_dir().join(format!("patter-ti-test-{}", std::process::id()));
        for (sub, name) in [("p", "patter"), ("78", "xyz")] {
            std::fs::create_dir_all(tmp.join(sub)).unwrap();
            std::fs::write(tmp.join(sub).join(name), b"").unwrap();
        }
        assert!(has_entry(&tmp, "patter"));
        assert!(has_entry(&tmp, "xyz"));
        assert!(!has_entry(&tmp, "other"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// The bundled entry compiles (where tic exists) and keeps what patter adds.
    #[test]
    fn bundled_entry_compiles() {
        for cap in ["Tc,", "Sync=", "Smulx=", "Setulc=", "BE=", "kbs=\\177", "use=xterm-256color"] {
            assert!(SOURCE.contains(cap), "{cap}");
        }
        let dir = std::env::temp_dir().join(format!("patter-tic-test-{}", std::process::id()));
        let src = dir.join("patter.terminfo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&src, SOURCE).unwrap();
        match std::process::Command::new("tic").arg("-x").arg("-o").arg(&dir).arg(&src).output() {
            Ok(out) => {
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                assert!(has_entry(&dir, "patter"));
            }
            Err(_) => eprintln!("tic not found; skipped"),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
