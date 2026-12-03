//! What the program is, stamped into it for `--version` and the About
//! window (`src/about.rs`), after the way of overlords' `build.rs`:
//!
//! - `PATTER_COMMIT`, as `main 9056171+`: the branch and the commit, `+` if
//!   what patter is built from differs from it (git's word, when the
//!   workspace is a repository's top level and git is there; else empty:
//!   sources unpacked inside some other repository are not at its commit).
//! - `PATTER_BUILD`, as `release, aarch64-apple-darwin, 2026-12-01 18:05
//!   UTC, rustc 1.100.0`: the profile, the target, when (UTC;
//!   `SOURCE_DATE_EPOCH` if it is set, for a build to be made again the
//!   same) and the compiler.
//! - `PATTER_TURBO_FERRET` and `PATTER_MINIQUAD`: the Turbo Ferret commit
//!   (the workspace's `Cargo.toml`) and the miniquad version (`Cargo.lock`)
//!   patter is built with; empty if they cannot be read.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What patter is built from, as paths in the workspace: what makes the
/// build "+" when it differs from the commit, and what runs this script
/// again when it changes. Every crate's sources and manifest (not its
/// tests, examples or fuzz corpus: they are not in the program), the
/// terminfo entry and the workspace's manifest and lock file.
fn sources(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = ["terminfo", "Cargo.toml", "Cargo.lock"].map(String::from).into();
    let mut crates: Vec<String> = std::fs::read_dir(root.join("crates"))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    crates.sort();
    for name in crates.iter().filter(|n| !n.starts_with('.')) {
        for part in ["src", "Cargo.toml", "build.rs"] {
            let path = format!("crates/{name}/{part}");
            if root.join(&path).exists() {
                v.push(path);
            }
        }
    }
    v
}

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    let sources = sources(&root);
    // A directory here means all that is in it.
    for source in &sources {
        println!("cargo:rerun-if-changed={}", root.join(source).display());
    }
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rustc-env=PATTER_COMMIT={}", commit(&root, &sources).unwrap_or_default());
    println!("cargo:rustc-env=PATTER_BUILD={}", build());
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
    println!("cargo:rustc-env=PATTER_TURBO_FERRET={}", turbo_ferret(&read("Cargo.toml")).unwrap_or_default());
    println!("cargo:rustc-env=PATTER_MINIQUAD={}", locked(&read("Cargo.lock"), "patter-miniquad").unwrap_or_default());
}

/// What `PATTER_BUILD` says (the module's doc).
fn build() -> String {
    let mut parts = Vec::new();
    parts.push(std::env::var("PROFILE").unwrap_or_default());
    parts.push(std::env::var("TARGET").unwrap_or_default());
    parts.push(when());
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    if let Some(version) = output(Command::new(rustc).arg("--version")) {
        // "rustc 1.100.0 (f8297e351 2026-10-28)": the name and the number.
        parts.push(version.split(" (").next().unwrap_or(&version).to_string());
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// The branch and the commit the sources are at, `+` after it if what
/// patter is built from has changes not committed (the files git does not
/// track count for nothing); None without git or a repository. The script
/// runs again when the commit does.
///
/// The repository must be the workspace's own: its top level is `root`.
/// Git answers from any directory inside a repository, and sources
/// unpacked in one (a distribution's packaging repository, a home
/// directory kept in git) were stamped with that repository's branch and
/// commit, and no `+`, since nothing of them is tracked there.
fn commit(root: &Path, sources: &[String]) -> Option<String> {
    let git = |args: &[&str]| output(Command::new("git").current_dir(root).args(args));
    let top = git(&["rev-parse", "--show-toplevel"])?;
    if std::fs::canonicalize(top).ok()? != std::fs::canonicalize(root).ok()? {
        return None;
    }
    let hash = git(&["rev-parse", "--short", "HEAD"])?;
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).filter(|b| b != "HEAD");
    // (Without the optional locks git does not write its index here, which
    // would run this script again at every build.)
    let mut status = vec!["--no-optional-locks", "status", "--porcelain", "--untracked-files=no", "--"];
    status.extend(sources.iter().map(String::as_str));
    let changed = git(&status).is_some_and(|s| !s.is_empty());
    // What changes when the commit does: `HEAD` and the index, and the
    // branch `HEAD` names, which in a worktree made by `git worktree` is in
    // the repository's common directory, not in the worktree's own.
    let real = |p: PathBuf| std::fs::canonicalize(p).ok();
    let dir = git(&["rev-parse", "--absolute-git-dir"]).map(PathBuf::from).and_then(real);
    // (Relative to where git ran, when it is the repository's own `.git`.)
    let common = git(&["rev-parse", "--git-common-dir"]).map(|d| root.join(d)).and_then(real);
    let common = common.filter(|c| Some(c) != dir.as_ref());
    let own = dir.iter().flat_map(|d| ["HEAD", "index", "refs", "packed-refs"].map(|f| d.join(f)));
    let shared = common.iter().flat_map(|d| ["refs", "packed-refs"].map(|f| d.join(f)));
    for path in own.chain(shared).filter(|p| p.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let plus = if changed { "+" } else { "" };
    Some(match branch {
        Some(branch) => format!("{branch} {hash}{plus}"),
        None => format!("{hash}{plus}"),
    })
}

/// The Turbo Ferret commit the workspace pins (`rev = "..."` on the
/// `turbo-ferret` line of its `Cargo.toml`), as git shortens one.
fn turbo_ferret(manifest: &str) -> Option<String> {
    let line = manifest.lines().find(|l| l.starts_with("turbo-ferret "))?;
    let rev = line.split("rev = \"").nth(1)?.split('"').next()?;
    let ok = rev.len() >= 7 && rev.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| rev[..7].to_string())
}

/// The version of package `name` in `Cargo.lock`.
fn locked(lock: &str, name: &str) -> Option<String> {
    let mut lines = lock.lines();
    lines.find(|l| *l == format!("name = \"{name}\""))?;
    let version = lines.next()?.strip_prefix("version = \"")?.strip_suffix('"')?;
    let ok = !version.is_empty() && version.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
    ok.then(|| version.to_string())
}

/// What a command prints, trimmed, if it ran and said it went well.
fn output(command: &mut Command) -> Option<String> {
    let out = command.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// When the build is made, to the minute, in UTC.
fn when() -> String {
    let epoch = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse::<u64>().ok());
    let secs = epoch.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    });
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    let (year, month, day) = civil(days);
    format!("{year}-{month:02}-{day:02} {:02}:{:02} UTC", rest / 3600, rest % 3600 / 60)
}

/// The date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
