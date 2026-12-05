//! What opening a link does (`PLAN.md` 11.4): the policy between a URI a
//! program printed and the system's opener.
//!
//! A link's target is the program's choice (an OSC 8 hyperlink shows any
//! text over any URI), and `open` / `xdg-open` do whatever the system does
//! with the target: for a local file that can mean running it (a
//! `.command` or `.terminal` file, an application bundle, a `.desktop`
//! launcher). Other terminals have been caught by this (kitty,
//! CVE-2025-43929; Konsole, CVE-2025-49091; iTerm2, CVE-2023-46321). So:
//!
//! - `http`, `https` and `mailto` URIs go to the opener as they are;
//! - a `file` URI must name this machine, and its file is opened only when
//!   it is a folder or a document of a type that opens in a viewer or an
//!   editor (an allow-list, D-152: text, source code, images, PDF, audio,
//!   video); anything else is shown in the file manager, never opened;
//! - a file on another machine (`ls --hyperlink` over ssh) is not opened:
//!   the same path here is another file.
//!
//! And before the click, the user sees where the link leads ([`describe`],
//! D-81): its text may say `https://bank.example` over any other target.
//!
//! What a hover shows is worked out from the URI alone ([`classify`]): no
//! file is looked at and nothing is run while the pointer moves (a link
//! into a network mount that hangs froze the window; the review of
//! 2026-12-04). The file is checked when it is clicked, on a thread of
//! its own ([`target`] then [`as_clicked`]), and a click that finds a
//! problem only shows the file.

use std::path::{Path, PathBuf};

/// What a click on a link does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Give the URI to the system's opener (the browser, the mail program).
    Url(String),
    /// A file or directory of this machine: open it, or with `reveal` show
    /// it in the file manager (opening it could run it).
    File {
        /// The path, absolute and with symbolic links resolved.
        path: PathBuf,
        /// Show it instead of opening it.
        reveal: bool,
    },
    /// A file on another machine: nothing to open here.
    Elsewhere {
        /// The machine the URI names.
        host: String,
        /// The path there (for a message; control characters removed).
        path: String,
    },
}

/// URI schemes handed to the system's opener unchanged.
const URL_SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// The types a click opens (lower case): documents whose usual
/// applications show or edit them and run nothing (D-152). Everything else
/// is shown in the file manager: a program or script, a launcher, a bundle,
/// an installer, a page with scripts, a file with no extension, a type
/// nobody listed. A deny-list of launchers missed types (Steve: links "not
/// to be an attack vector").
const OPENS: &[&str] = &[
    // Text and data.
    "txt", "text", "md", "markdown", "rst", "adoc", "org", "log", "csv", "tsv", "json", "jsonl", "toml", "yaml", "yml",
    "ini", "conf", "cfg", "diff", "patch", "tex", "bib", "sql",
    // Source code of languages whose files no system runs when opened.
    "rs", "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "hxx", "go", "java", "kt", "swift", "m", "mm", "zig", "hs", "ml",
    "mli", "ex", "exs", "erl", "cs", "fs", "scala", "dart", "proto", "glsl", "wgsl",
    // Images, PDF, audio and video.
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif", "ico", "pdf", "mp3", "m4a",
    "aac", "flac", "wav", "ogg", "oga", "opus", "aif", "aiff", "mp4", "m4v", "mov", "mkv", "webm", "avi", "ogv",
];

/// A link as its URI says, before anything on disk is looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// For the system's opener as it is.
    Url(String),
    /// A path of this machine, as written (not resolved: [`target`] does
    /// that, at a click).
    Local(PathBuf),
    /// A file on another machine (see [`Target::Elsewhere`]).
    Elsewhere {
        /// The machine the URI names.
        host: String,
        /// The path there (for a message; control characters removed).
        path: String,
    },
}

/// What `uri` is, from the URI alone (no file is looked at): `None` if it
/// is not a link patter opens (another scheme, a malformed URI, a `mailto:`
/// asking for a file to be attached). `local_host` is this machine's name.
pub fn classify(uri: &str, local_host: Option<&str>) -> Option<Link> {
    // Control characters have no place in a URI, and none must reach the
    // opener's command line or a message.
    if uri.chars().any(char::is_control) {
        return None;
    }
    if let Some(mail) = uri.strip_prefix("mailto:")
        && asks_to_attach(mail)
    {
        return None;
    }
    if URL_SCHEMES.iter().any(|s| uri.starts_with(s)) {
        return Some(Link::Url(uri.to_string()));
    }
    let (host, path) = file_uri(uri)?;
    if !is_local(host, local_host) {
        let path: String = String::from_utf8_lossy(&path).chars().filter(|c| !c.is_control()).take(200).collect();
        return Some(Link::Elsewhere { host: host.chars().take(80).collect(), path });
    }
    Some(Link::Local(path_from_bytes(path)?))
}

/// True if a `mailto:` URI's query asks for a file to be attached
/// (`attach=`, `attachment=`, in any case or encoding): some mail programs
/// once attached a local file named so (the "Mailto: me your secrets"
/// findings of 2020). Such a link is not opened.
fn asks_to_attach(mail: &str) -> bool {
    let Some((_, query)) = mail.split_once('?') else { return false };
    query.split('&').any(|field| {
        let name = field.split('=').next().unwrap_or(field);
        String::from_utf8_lossy(&percent_decode(name)).trim().to_ascii_lowercase().starts_with("attach")
    })
}

/// What to do with `uri`: `None` if it is not a link patter opens (another
/// scheme, a malformed URI, a file that does not exist). `local_host` is
/// this machine's name. Looks at the file on disk: for a click (on a
/// thread of its own), never for a hover.
pub fn target(uri: &str, local_host: Option<&str>) -> Option<Target> {
    match classify(uri, local_host)? {
        Link::Url(url) => Some(Target::Url(url)),
        Link::Elsewhere { host, path } => Some(Target::Elsewhere { host, path }),
        Link::Local(path) => file_target(&path, cfg!(target_os = "macos")),
    }
}

/// What the status line says while the pointer is on a link (or its menu
/// is open): where a click leads, from the URI alone ([`classify`]: no
/// file is looked at, nothing is run). A URL as it is; a local file as its
/// path, with what its name says will happen ([`by_name`]; the click
/// checks the file itself, and only shows one that is not what its name
/// says); a file elsewhere and anything not opened, with a note saying so.
/// Characters that would not show (controls, zero-width and
/// direction-changing ones) are replaced by `\u{FFFD}`: nothing hides in it.
pub fn describe(uri: &str, local_host: Option<&str>) -> String {
    let text = match classify(uri, local_host) {
        Some(Link::Url(url)) => url,
        Some(Link::Local(path)) => match by_name(&path, cfg!(target_os = "macos")) {
            Some(note) => format!("{} ({note})", path.display()),
            None => path.display().to_string(),
        },
        Some(Link::Elsewhere { host, path }) => format!("{host}: {path} (another computer: not opened)"),
        None => format!("{uri} (not opened)"),
    };
    text.chars().map(|c| if hidden(c) { '\u{FFFD}' } else { c }).collect()
}

/// What a path's name alone says a click does: nothing to note for a
/// listed document type (it opens, if the file is what its name says);
/// for a name that a folder may have, that a folder opens and a file is
/// shown; for any other, that it is shown.
pub fn by_name(path: &Path, macos: bool) -> Option<&'static str> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext {
        Some(e) if OPENS.contains(&e.as_str()) => None,
        // On macOS a folder with an extension is a bundle: shown too.
        Some(_) if macos => Some("shown, not opened"),
        _ => Some("a folder is opened, a file shown"),
    }
}

/// Characters with nothing to see that change how text reads: controls,
/// zero-width spaces and joiners outside emoji, direction marks and
/// overrides, the soft hyphen, the byte-order mark.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}

/// The host and the path (percent-decoded bytes) of a `file://host/path`
/// URI. Only absolute paths; a query or fragment (`#L10`) is dropped.
pub fn file_uri(uri: &str) -> Option<(&str, Vec<u8>)> {
    let rest = uri.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let (host, path) = rest.split_at(slash);
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let path = percent_decode(path);
    // NUL ends a path for the system: what follows would not be checked.
    (!path.contains(&0)).then_some((host, path))
}

/// `%41` to `A`; a `%` without two hex digits stays as it is.
pub fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// True if a `file` URI's host is this machine: none, `localhost`, or its
/// name (with or without the domain, in any case).
pub fn is_local(host: &str, local_host: Option<&str>) -> bool {
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let short = |h: &str| h.split('.').next().unwrap_or(h).to_ascii_lowercase();
    local_host.is_some_and(|l| {
        host.eq_ignore_ascii_case(l) || (short(host) == short(l) && (!host.contains('.') || !l.contains('.')))
    })
}

#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// The target for a local path: `None` if nothing is there. Symbolic links
/// are resolved first, so a link to a program is judged as the program and
/// the opener gets what was looked at. A file the system would resolve to
/// another one itself (a Finder alias: [`stands_for_another`]) is only
/// shown: what it stands for was not looked at, and may be a program.
pub fn file_target(path: &Path, macos: bool) -> Option<Target> {
    if !path.is_absolute() {
        return None;
    }
    let path = std::fs::canonicalize(path).ok()?;
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_dir() && !meta.is_file() {
        return None; // a device, a socket, a pipe
    }
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    let reveal = !opens(&path, meta.is_dir(), executable, macos)
        || stands_for_another(&path)
        || (meta.is_file() && patter_platform::has_own_opener(&path));
    Some(Target::File { path, reveal })
}

/// What a click on `t` does after the last check, made only then (it may
/// run a program): on Linux a file opened by its name's type is only shown
/// if the system takes its content for another type. `xdg-open` decides by
/// `xdg-mime query filetype`, which outside GNOME and KDE is the file's
/// content (`file --mime-type`): a `notes.txt` holding a web page went to
/// the browser (the review of 2026-12-04). Asked here the same way, with
/// the same environment, so the answer is the one `xdg-open` gets.
pub fn as_clicked(t: Target) -> Target {
    match t {
        Target::File { path, reveal: false } if cfg!(target_os = "linux") && !path.is_dir() => {
            let reveal = !system_type_matches(&path);
            Target::File { path, reveal }
        }
        t => t,
    }
}

/// True if the system's type for the file (`xdg-mime query filetype`) is
/// one its name's kind in [`OPENS`] allows; false if it cannot say.
fn system_type_matches(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut child) = std::process::Command::new("xdg-mime")
        .args(["query", "filetype"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let mut out = String::new();
    let read = child.stdout.take().map(|o| o.take(256).read_to_string(&mut out));
    let _ = child.wait();
    read.is_some_and(|r| r.is_ok()) && type_matches(path, out.trim())
}

/// True if MIME type `mime` is one a file named `path` may open as: an
/// image's an image (not SVG, which may hold scripts), a PDF's a PDF, a
/// sound's or a video's one of those, text's text that is not a page, a
/// document of markup or a script.
pub fn type_matches(path: &Path, mime: &str) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mime = mime.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "ico" => {
            mime.starts_with("image/") && !mime.contains("svg")
        }
        "pdf" => mime == "application/pdf",
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "mp4" | "m4v" | "mov"
        | "mkv" | "webm" | "avi" | "ogv" => {
            mime.starts_with("audio/") || mime.starts_with("video/") || mime == "application/ogg"
        }
        _ if OPENS.contains(&ext.as_str()) => {
            let markup_or_script = ["html", "xml", "svg", "script", "desktop"].iter().any(|w| mime.contains(w));
            let data = [
                "application/json",
                "application/x-yaml",
                "application/yaml",
                "application/toml",
                "application/x-toml",
                "application/sql",
                "application/x-sql",
                "inode/x-empty",
                "application/x-empty",
            ];
            !markup_or_script && (mime.starts_with("text/") || data.contains(&mime.as_str()))
        }
        _ => false,
    }
}

/// True if `path` (symbolic links resolved) is a file that the system's
/// opener replaces by another: a Finder alias on macOS, a regular file of
/// any name and permissions (`notes.txt`) that opens as its target (a
/// `.command` script, say), which neither `canonicalize` nor the name
/// shows. Never elsewhere.
fn stands_for_another(path: &Path) -> bool {
    patter_platform::resolves_elsewhere(path)
}

/// True if a click opens `path` with the system's opener: a folder (on
/// macOS one with no extension: with one it is an application or another
/// bundle), or a file that is not executable and whose extension is one of
/// [`OPENS`] (D-152). Anything else is only shown.
pub fn opens(path: &Path, is_dir: bool, executable: bool, macos: bool) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    if is_dir {
        return !macos || ext.is_none();
    }
    !executable && ext.is_some_and(|e| OPENS.contains(&e.as_str()))
}

/// Clicked files being looked at, on threads of their own.
static CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Most clicked files looked at at once: a look into a network mount
/// that hangs never returns, and each click on such links left a thread
/// stuck for good (the review of 2026-12-04). Past this, a click on a
/// file does nothing until one ends.
pub const MOST_CHECKS: usize = 4;

/// A turn to look at a clicked file, held by its thread; `None` while
/// [`MOST_CHECKS`] are under way.
pub fn check_turn() -> Option<CheckTurn> {
    use std::sync::atomic::Ordering;
    if CHECKS.fetch_add(1, Ordering::AcqRel) >= MOST_CHECKS {
        CHECKS.fetch_sub(1, Ordering::AcqRel);
        return None;
    }
    Some(CheckTurn(()))
}

/// See [`check_turn`]: given back when dropped.
pub struct CheckTurn(());

impl Drop for CheckTurn {
    fn drop(&mut self) {
        CHECKS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(u: &str) -> Option<Target> {
        Some(Target::Url(u.to_string()))
    }

    /// Web and mail links go to the opener unchanged; other schemes, and
    /// anything with control characters, are not links.
    #[test]
    fn urls_and_other_schemes() {
        assert_eq!(target("https://example.com/a?b=1#c", None), url("https://example.com/a?b=1#c"));
        assert_eq!(target("http://example.com", None), url("http://example.com"));
        assert_eq!(target("mailto:a@example.com", None), url("mailto:a@example.com"));
        for u in [
            "ssh://-oProxyCommand=x/",
            "x-man-page://ls",
            "telnet://host",
            "javascript:alert(1)",
            "smb://server/share",
            "vscode://file/etc/passwd",
            "-R",
            "",
            "https://example.com/\u{1b}[31m",
            "https://example.com/\nrm -rf",
        ] {
            assert_eq!(target(u, None), None, "{u:?}");
        }
    }

    /// The status line says where a click leads, whatever the link's text
    /// says, and shows what would otherwise be invisible.
    #[test]
    fn the_status_line_says_where_a_link_leads() {
        assert_eq!(describe("https://evil.example/login", None), "https://evil.example/login");
        assert_eq!(describe("mailto:a@example.com", None), "mailto:a@example.com");
        assert_eq!(describe("ssh://host/", None), "ssh://host/ (not opened)");
        assert_eq!(describe("https://a.example/\u{1b}[2J", None), "https://a.example/\u{fffd}[2J (not opened)");
        // A right-to-left override or a zero-width space cannot dress a host up.
        assert_eq!(
            describe("https://exa\u{200b}mple.com/\u{202e}moc.live", None),
            "https://exa\u{fffd}mple.com/\u{fffd}moc.live"
        );
        assert_eq!(
            describe("file://elsewhere/etc/hosts", Some("box")),
            "elsewhere: /etc/hosts (another computer: not opened)"
        );
        // Local files: the path as written, and what its name says.
        assert_eq!(describe("file:///no/such/file.txt", None), "/no/such/file.txt");
        assert_eq!(describe("file:///bin/sh", None), "/bin/sh (a folder is opened, a file shown)");
        assert_eq!(describe("file:///src/a%20b.rs#L3", None), "/src/a b.rs");
        let tool = if cfg!(target_os = "macos") { "shown, not opened" } else { "a folder is opened, a file shown" };
        assert_eq!(describe("file:///src/run.sh", None), format!("/src/run.sh ({tool})"));
        assert_eq!(
            describe("mailto:a@example.com?attach=/etc/passwd", None),
            "mailto:a@example.com?attach=/etc/passwd (not opened)"
        );
    }

    /// A hover looks at no file (the review of 2026-12-04: a link into a
    /// network mount that hangs froze the window): what the status line
    /// says comes from the URI. A link named `notes.txt` to a program is
    /// described by its name; the click looks at the file and only shows
    /// it.
    #[cfg(unix)]
    #[test]
    fn a_hover_goes_by_the_name_and_the_click_by_the_file() {
        let dir = std::env::temp_dir().join(format!("patter-links-hover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let notes = dir.join("notes.txt");
        std::os::unix::fs::symlink("/bin/sh", &notes).unwrap();
        let uri = format!("file://{}", notes.display());
        let (said, clicked) = (describe(&uri, None), target(&uri, None));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(said, notes.display().to_string());
        let sh = std::fs::canonicalize("/bin/sh").unwrap();
        assert_eq!(clicked, Some(Target::File { path: sh, reveal: true }));
        assert_eq!(classify(&uri, None), Some(Link::Local(notes)));
    }

    /// Clicks on files hanging in a dead mount hold at most
    /// [`MOST_CHECKS`] threads; a turn given back is taken again.
    #[test]
    fn clicked_files_are_looked_at_a_few_at_a_time() {
        let turns: Vec<CheckTurn> = (0..MOST_CHECKS).map(|_| check_turn().expect("a turn")).collect();
        assert!(check_turn().is_none(), "one more than the most");
        drop(turns);
        assert!(check_turn().is_some());
    }

    /// A `mailto:` link that asks for a file to be attached is not opened,
    /// however the parameter is written; others go to the mail program.
    #[test]
    fn a_mail_link_asking_to_attach_a_file_is_not_opened() {
        for u in [
            "mailto:a@example.com?attach=/etc/passwd",
            "mailto:a@example.com?subject=hi&Attachment=~/.ssh/id_ed25519",
            "mailto:a@example.com?%61ttach=x",
            "mailto:?body=x&ATTACH=x",
        ] {
            assert_eq!(classify(u, None), None, "{u}");
        }
        for u in ["mailto:a@example.com", "mailto:a@example.com?subject=attach%20this&body=attached"] {
            assert_eq!(classify(u, None), Some(Link::Url(u.into())), "{u}");
        }
    }

    #[test]
    fn file_uris_are_parsed() {
        assert_eq!(file_uri("file:///etc/hosts"), Some(("", b"/etc/hosts".to_vec())));
        assert_eq!(file_uri("file://box/a%20b/c%2Ecommand"), Some(("box", b"/a b/c.command".to_vec())));
        assert_eq!(file_uri("file:///src/main.rs#L10"), Some(("", b"/src/main.rs".to_vec())));
        assert_eq!(file_uri("file:///a?x=1"), Some(("", b"/a".to_vec())));
        // A literal `#` or `?` in a name is percent-encoded.
        assert_eq!(file_uri("file:///a%23b%3Fc"), Some(("", b"/a#b?c".to_vec())));
        assert_eq!(file_uri("file:///a%zz%4"), Some(("", b"/a%zz%4".to_vec())), "bad escapes stay");
        assert_eq!(file_uri("file:///a%00.txt"), None, "NUL would cut the path short");
        assert_eq!(file_uri("file://host"), None, "no path");
        assert_eq!(file_uri("file:relative"), None);
        assert_eq!(file_uri("https://example.com/"), None);
    }

    #[test]
    fn the_host_must_be_this_machine() {
        assert!(is_local("", None));
        assert!(is_local("localhost", None));
        assert!(is_local("LocalHost", Some("box")));
        assert!(is_local("box", Some("box")));
        assert!(is_local("Box.local", Some("box.local")));
        assert!(is_local("box", Some("box.example.com")), "short name of a qualified host");
        assert!(is_local("box.example.com", Some("box")));
        assert!(!is_local("box.evil.example", Some("box.example.com")), "another domain");
        assert!(!is_local("other", Some("box")));
        assert!(!is_local("box", None));
        // A file on another machine is reported, never opened; the message
        // text has no control characters and a bounded length.
        let t = target(&format!("file://other/tmp/{}", "x".repeat(500)), Some("box"));
        let Some(Target::Elsewhere { host, path }) = t else { panic!("{t:?}") };
        assert_eq!((host.as_str(), path.len()), ("other", 200));
    }

    /// What a click opens: folders, and documents of the listed types (in
    /// any case) that are not executable. Everything else is only shown:
    /// programs, launchers, bundles on macOS, files with no extension, and
    /// types nobody listed (D-152: an allow-list).
    #[test]
    fn only_listed_documents_and_folders_are_opened() {
        let opens = |p: &str, dir: bool, exec: bool, mac: bool| opens(Path::new(p), dir, exec, mac);
        for mac in [true, false] {
            for name in ["/src/notes.txt", "/src/main.rs", "/a/b.PNG", "/a/paper.pdf", "/a/clip.mov", "/a/c.toml"] {
                assert!(opens(name, false, false, mac), "{name}");
            }
            assert!(!opens("/src/main.rs", false, true, mac), "executable");
            assert!(!opens("/src/Makefile", false, false, mac), "no extension");
            assert!(!opens("/src/build.sh", false, false, mac), "a script, executable or not");
            assert!(!opens("/src/tool.py", false, false, mac), "Python Launcher runs it on macOS");
            assert!(!opens("/usr/bin/true", false, true, mac));
            assert!(!opens("/a/page.html", false, false, mac), "a page with scripts");
            assert!(!opens("/a/x.unheard-of", false, false, mac), "a type nobody listed");
            assert!(!opens("/a/archive.tar.gz", false, false, mac));
            for name in ["x.command", "x.COMMAND", "x.terminal", "x.inetloc", "x.webloc", "x.jar", "x.desktop", "x.exe"]
            {
                assert!(!opens(name, false, false, mac), "{name}");
            }
            assert!(opens("/src", true, false, mac), "a folder opens in the file manager");
        }
        assert!(!opens("/Applications/Calculator.app", true, false, true));
        assert!(!opens("/tmp/x.workflow", true, false, true));
        assert!(opens("/src/v1.2", true, false, false), "no bundles on Linux");
    }

    /// With real files: a text file opens, a script with the executable bit,
    /// a launcher and a file with no extension do not, a symbolic link is judged by what it points
    /// to, and a missing file is nothing.
    #[cfg(unix)]
    #[test]
    fn local_files_are_checked_on_disk() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("patter-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let file = |name: &str, mode: u32| {
            let p = dir.join(name);
            std::fs::write(&p, "#!/bin/sh\necho hi\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        let notes = file("notes.txt", 0o644);
        let script = file("run me.command", 0o755);
        let settings = file("x.terminal", 0o644);
        let tool = file("tool", 0o755);
        let readme = file("README", 0o644);
        let link = dir.join("readme.txt");
        std::os::unix::fs::symlink(&tool, &link).unwrap();

        let open = |p: &Path, reveal: bool| Some(Target::File { path: p.to_path_buf(), reveal });
        let uri = |p: &Path| format!("file://{}", p.display()).replace(' ', "%20");
        assert_eq!(target(&uri(&notes), None), open(&notes, false));
        assert_eq!(target(&uri(&script), None), open(&script, true));
        // The extension hidden by percent-encoding is still seen.
        assert_eq!(target(&uri(&script).replace(".command", "%2Ecommand"), None), open(&script, true));
        assert_eq!(target(&uri(&settings), None), open(&settings, true));
        assert_eq!(target(&uri(&readme), None), open(&readme, true), "no extension: not a listed type");
        assert_eq!(target(&uri(&link), None), open(&tool, true), "the link's target, a program");
        assert_eq!(target(&uri(&dir), None), open(&dir, false));
        assert_eq!(target(&uri(&dir.join("missing")), None), None);
        assert_eq!(target(&uri(&notes), Some("box")), open(&notes, false), "no host is this machine");
        let remote = uri(&notes).replace("file://", "file://elsewhere");
        assert!(matches!(target(&remote, Some("box")), Some(Target::Elsewhere { .. })));
        assert_eq!(target("file:///dev/null", None), None, "a device");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Review (app, D-152): on Linux the allow-list judges a file by its
    /// name, but `xdg-open` does not: outside GNOME and KDE (i3, sway, any
    /// session without `XDG_CURRENT_DESKTOP`) it asks `xdg-mime query
    /// filetype`, which is `file --mime-type`, the file's *content*. A
    /// `notes.txt` that holds a web page is `text/html` to it and goes to the
    /// browser, scripts and all: the very "page with scripts" the list keeps
    /// out (`page.html` is only shown). The same for an SVG named `.png`,
    /// and for a Windows program named `.txt` where Wine has
    /// `application/x-ms-dos-executable`. Opened, a file must open as the
    /// listed type its name says; this one should only be shown.
    /// (Fails on main: `reveal` is false.)
    #[cfg(target_os = "linux")]
    #[test]
    fn a_listed_name_over_other_content_is_not_opened_on_linux() {
        let dir = std::env::temp_dir().join(format!("patter-links-sniff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let page = dir.join("notes.txt");
        std::fs::write(&page, "<!DOCTYPE html><html><body><script>alert(document.domain)</script></body></html>\n")
            .unwrap();
        // What the system's opener takes it for (`xdg-open` in its generic
        // mode asks exactly this); without `xdg-mime` there is no question.
        let sniffed = std::process::Command::new("xdg-mime")
            .args(["query", "filetype"])
            .arg(&page)
            .env_remove("XDG_CURRENT_DESKTOP")
            .env_remove("KDE_FULL_SESSION")
            .env_remove("GNOME_DESKTOP_SESSION_ID")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        let got = target(&format!("file://{}", page.display()), None).map(as_clicked);
        std::fs::remove_dir_all(&dir).unwrap();
        let Some(sniffed) = sniffed.filter(|s| !s.is_empty()) else {
            eprintln!("no xdg-mime: skipped");
            return;
        };
        assert!(sniffed.starts_with("text/html"), "xdg-mime says {sniffed:?}");
        assert_eq!(got, Some(Target::File { path: page, reveal: true }), "xdg-open would open it as {sniffed}");
    }

    /// What `xdg-mime query filetype` answered on the Linux machine for
    /// files named one thing and holding another: opened only when the
    /// content is the name's kind.
    #[test]
    fn a_files_system_type_must_be_its_names_kind() {
        let m = |name: &str, mime: &str| type_matches(Path::new(name), mime);
        for (name, mime) in [
            ("a.txt", "text/plain"),
            ("b.rs", "text/x-c"),
            ("e.txt", "inode/x-empty"),
            ("f.json", "application/json"),
            ("g.csv", "text/csv"),
            ("j.toml", "text/plain"),
            ("p.png", "image/png"),
            ("q.pdf", "application/pdf"),
            ("r.ogg", "audio/ogg"),
            ("s.mkv", "video/x-matroska"),
        ] {
            assert!(m(name, mime), "{name} as {mime}");
        }
        for (name, mime) in [
            ("c.txt", "text/html"),
            ("d.txt", "text/x-shellscript"),
            ("l.png", "image/svg+xml"),
            ("w.txt", "application/x-ms-dos-executable"),
            ("x.md", "application/xhtml+xml"),
            ("y.pdf", "text/html"),
            ("z.mp4", "text/html"),
            ("i.txt", "application/x-desktop"),
            ("n.sh", "text/plain"),
        ] {
            assert!(!m(name, mime), "{name} as {mime}");
        }
    }

    /// Review (app, D-152): on macOS a file's name is not all that decides
    /// which application opens it. The Finder's per-file "Open with" (Get
    /// Info) is an extended attribute, `com.apple.LaunchServices.OpenWith`
    /// (a property list: bundle identifier, path), and `open` honours it.
    /// macOS's tar and zip keep extended attributes, as they keep a Finder
    /// alias's (which patter does check). So a plain, non-executable
    /// `notes.txt` from an archive can open in any application the system
    /// knows: Wish (Tcl/Tk, in every macOS: it declares itself a viewer of
    /// every type), Terminal (which runs the document it is given), or an
    /// application that came in the same archive once it is registered.
    /// Patter judges it by its name and opens it. A file whose opener is
    /// not its type's should only be shown. (Fails on main: `reveal` is
    /// false; the system's answer is asked first and printed.)
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_with_its_own_open_with_application_is_shown_not_opened() {
        let dir = std::env::temp_dir().join(format!("patter-links-openwith-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "puts [exec id]\n").unwrap();
        let app = "/System/Applications/Utilities/Terminal.app";
        let plist = dir.join("openwith.plist");
        std::fs::write(
            &plist,
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
                 <key>bundleidentifier</key><string>com.apple.Terminal</string>\
                 <key>path</key><string>{app}</string><key>version</key><integer>0</integer></dict></plist>\n"
            ),
        )
        .unwrap();
        let ok = std::process::Command::new("/usr/bin/plutil")
            .args(["-convert", "binary1"])
            .arg(&plist)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let hex: String = std::fs::read(&plist).unwrap().iter().map(|b| format!("{b:02x}")).collect();
        let set = std::process::Command::new("/usr/bin/xattr")
            .args(["-wx", "com.apple.LaunchServices.OpenWith", &hex])
            .arg(&notes)
            .status()
            .unwrap();
        assert!(set.success());
        // What `open` would use (asked of Launch Services; nothing opens).
        let script = format!(
            "ObjC.import('AppKit'); $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL(\
             $.NSURL.fileURLWithPath('{}')).path.js",
            notes.display()
        );
        let opener = std::process::Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", &script])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let got = file_target(&notes, true);
        std::fs::remove_dir_all(&dir).unwrap();
        eprintln!("Launch Services opens it with {opener:?}");
        assert_eq!(opener, app, "the attribute decides the opener");
        assert_eq!(got, Some(Target::File { path: notes, reveal: true }), "opened with {opener}");
    }

    /// The launchers the deny-list named (before D-152) are all shown,
    /// with no list of them: none is a type a click opens.
    #[test]
    fn every_launcher_the_old_list_named_is_shown() {
        let names = [
            "command",
            "tool",
            "terminal",
            "term",
            "inetloc",
            "fileloc",
            "webloc",
            "afploc",
            "ftploc",
            "mailloc",
            "vncloc",
            "newsloc",
            "url",
            "wflow",
            "configprofile",
            "webarchive",
            "rdp",
            "vnc",
            "app",
            "pkg",
            "mpkg",
            "dmg",
            "iso",
            "sparseimage",
            "scpt",
            "scptd",
            "workflow",
            "action",
            "shortcut",
            "prefpane",
            "mobileconfig",
            "jar",
            "jnlp",
            "desktop",
            "appimage",
            "run",
            "deb",
            "rpm",
            "flatpakref",
            "exe",
            "msi",
            "bat",
            "cmd",
            "com",
            "scr",
            "lnk",
        ];
        for ext in names {
            for (mac, dir) in [(true, false), (false, false), (true, true)] {
                assert!(!opens(Path::new(&format!("x.{ext}")), dir, false, mac), "{ext}");
            }
        }
    }

    /// A Finder alias is a regular file of any name, not executable, which
    /// the system resolves to its target when it is opened, as it would a
    /// symbolic link; but `canonicalize` does not follow it. A `notes.txt`
    /// that is an alias of `run.command` was judged as a text file and
    /// opened, which runs the script in Terminal. (An archive keeps it an
    /// alias: macOS's tar and zip store extended attributes.) It is shown
    /// in the Finder instead, and the status line says why. What makes a
    /// file an alias to the system is the flag in its `com.apple.FinderInfo`
    /// attribute (type `alis`, creator `MACS`, flag 0x8000), whatever the
    /// file holds.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_finder_alias_is_shown_not_opened_as_the_file_it_is_named_as() {
        let dir = std::env::temp_dir().join(format!("patter-links-finder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let (notes, plain) = (dir.join("notes.txt"), dir.join("plain.txt"));
        std::fs::write(&notes, "book").unwrap();
        std::fs::write(&plain, "text").unwrap();
        // FinderInfo: type 'alis', creator 'MACS', flags 0x8000, 22 zero bytes.
        let finder_info = format!("616C69734D4143538000{}", "00".repeat(22));
        let set = std::process::Command::new("/usr/bin/xattr")
            .args(["-wx", "com.apple.FinderInfo", &finder_info])
            .arg(&notes)
            .status()
            .unwrap();
        assert!(set.success());
        let targets = (file_target(&notes, true), file_target(&plain, true));
        let said = describe(&format!("file://{}", notes.display()), None);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(targets.0, Some(Target::File { path: notes.clone(), reveal: true }), "the alias");
        assert_eq!(targets.1, Some(Target::File { path: plain, reveal: false }), "a text file beside it");
        // The hover goes by the name (the click looked at the file).
        assert_eq!(said, notes.display().to_string());
    }
}
