//! The build stamp (`build.rs`, run here as cargo runs it, in repositories
//! made for the purpose) and the packaging (`packaging/macos`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(out.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn have_git() -> bool {
    let there = Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success());
    if !there {
        eprintln!("no git: skipped");
    }
    there
}

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patter-stamp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// git in `dir`, as somebody with a name (commits need one).
fn git(dir: &Path, args: &[&str]) -> String {
    let mut c = Command::new("git");
    c.current_dir(dir).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    c.args(["-c", "user.name=somebody", "-c", "user.email=somebody@example.com", "-c", "commit.gpgsign=false"]);
    run(c.args(args)).trim().to_string()
}

/// A workspace like patter's, as far as the build script looks: the
/// manifests, a lock file, one source file.
fn sources(root: &Path) {
    std::fs::create_dir_all(root.join("crates/patter/src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(root.join("Cargo.lock"), "version = 4\n").unwrap();
    std::fs::write(root.join("crates/patter/Cargo.toml"), "[package]\nname = \"patter\"\n").unwrap();
    std::fs::write(root.join("crates/patter/src/main.rs"), "fn main() {}\n").unwrap();
}

/// What the build script prints for the workspace at `root`.
fn stamp(root: &Path) -> String {
    static SCRIPT: OnceLock<PathBuf> = OnceLock::new();
    let script = SCRIPT.get_or_init(|| {
        let script = scratch("script").join("stamp");
        run(Command::new("rustc")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--edition", "2024", "-o"])
            .arg(&script)
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs")));
        script
    });
    run(Command::new(script)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("CARGO_MANIFEST_DIR", root.join("crates/patter"))
        .env("PROFILE", "release")
        .env("TARGET", "aarch64-apple-darwin"))
}

fn stamped_commit(out: &str) -> &str {
    out.lines().find_map(|l| l.strip_prefix("cargo:rustc-env=PATTER_COMMIT=")).expect("a stamp")
}

/// What the script asks cargo to watch.
fn watched(out: &str) -> Vec<&str> {
    out.lines().filter_map(|l| l.strip_prefix("cargo:rerun-if-changed=")).collect()
}

/// `build.rs` stamps "the branch and the commit the sources are at". It
/// asked git from the workspace's directory and took whatever repository
/// git found *around* it: sources unpacked from an archive inside another
/// repository (a distribution's packaging repository, where `makepkg` and
/// its like unpack under `src/`; a home directory kept in git) were stamped
/// with that repository's branch and commit, and no `+`, since untracked
/// files count for nothing. `patter --version` and About then named a
/// commit that is not patter's at all, in the line users paste into bug
/// reports.
///
/// Here: a repository with one commit, and patter's sources untracked in a
/// directory of it. The stamp is empty.
#[test]
fn the_stamp_is_not_the_commit_of_a_repository_around_the_sources() {
    if !have_git() {
        return;
    }
    let outer = scratch("around");
    let root = outer.join("src/patter-0.3.1");
    sources(&root);
    std::fs::write(outer.join("PKGBUILD"), "pkgname=patter\n").unwrap();
    git(&outer, &["init", "-q", "-b", "packaging"]);
    git(&outer, &["add", "PKGBUILD"]);
    git(&outer, &["commit", "-q", "-m", "the package's recipe"]);
    let out = stamp(&root);
    let _ = std::fs::remove_dir_all(&outer);
    assert_eq!(stamped_commit(&out), "", "these sources are in no commit of any repository");
}

/// In its own repository the stamp is the branch and the commit, with `+`
/// once a source differs from it; and in a worktree made by `git worktree`
/// too, where the branches are files of the repository's common directory:
/// the script watched only the worktree's own git directory, which has no
/// `refs`, so the stamp of a worktree did not follow its branch being moved
/// from elsewhere (`git branch -f`, a fetch into it).
#[test]
fn the_stamp_in_a_repository_and_in_a_worktree_of_it() {
    if !have_git() {
        return;
    }
    let tmp = scratch("own");
    let root = tmp.join("patter");
    sources(&root);
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "patter"]);
    let hash = git(&root, &["rev-parse", "--short", "HEAD"]);
    let out = stamp(&root);
    assert_eq!(stamped_commit(&out), format!("main {hash}"));
    let dot_git = root.join(".git");
    let watch = |out: &str, p: PathBuf| watched(out).contains(&p.to_str().unwrap());
    assert!(watch(&out, dot_git.join("HEAD")) && watch(&out, dot_git.join("refs")), "{:?}", watched(&out));
    assert_eq!(watched(&out).iter().filter(|w| w.ends_with("/refs")).count(), 1, "once: {:?}", watched(&out));

    std::fs::write(root.join("crates/patter/src/main.rs"), "fn main() { /* changed */ }\n").unwrap();
    assert_eq!(stamped_commit(&stamp(&root)), format!("main {hash}+"));

    let tree = tmp.join("tree");
    git(&root, &["worktree", "add", "-q", "-b", "side", tree.to_str().unwrap()]);
    let out = stamp(&tree);
    assert_eq!(stamped_commit(&out), format!("side {hash}"), "the worktree's branch, nothing changed in it");
    assert!(watch(&out, dot_git.join("worktrees/tree/HEAD")), "its own HEAD: {:?}", watched(&out));
    assert!(watch(&out, dot_git.join("refs")), "the branches, in the common directory: {:?}", watched(&out));
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Programs run in a terminal ask for the camera, the microphone, the
/// user's folders or to control other applications (`osascript -e 'tell
/// application "Finder" ...'`, `ffmpeg -f avfoundation`, a video call from
/// the command line) as the application responsible for them: the
/// terminal. macOS shows its consent prompt only if that application's
/// `Info.plist` says what the access is for; without the key the request
/// is refused with no prompt (Apple events: error -1743) or the asking
/// program is killed (camera, microphone). Terminal, iTerm2, kitty,
/// Alacritty and WezTerm all carry these keys for the programs they run.
#[test]
fn the_bundle_lets_its_programs_ask_for_what_macos_guards() {
    let plist = std::fs::read_to_string(workspace().join("packaging/macos/Info.plist")).unwrap();
    let keys = [
        "NSAppleEventsUsageDescription",
        "NSCameraUsageDescription",
        "NSMicrophoneUsageDescription",
        "NSContactsUsageDescription",
        "NSCalendarsUsageDescription",
        "NSRemindersUsageDescription",
        "NSLocationUsageDescription",
        "NSBluetoothAlwaysUsageDescription",
        "NSLocalNetworkUsageDescription",
        "NSSpeechRecognitionUsageDescription",
        "NSDesktopFolderUsageDescription",
        "NSDocumentsFolderUsageDescription",
        "NSDownloadsFolderUsageDescription",
        "NSRemovableVolumesUsageDescription",
        "NSNetworkVolumesUsageDescription",
    ];
    for key in keys {
        // The key, and after it what the prompt says: who asks.
        let after = plist.split(&format!("<key>{key}</key>")).nth(1).unwrap_or_else(|| panic!("no {key}"));
        let text = after.split("</string>").next().unwrap().split("<string>").nth(1).expect("a string");
        assert!(text.starts_with("A program running in patter would like "), "{key}: {text}");
    }
}

/// `make-app.sh` ends by saying how to install. It said `cp -R <app>
/// /Applications/`: over a Patter.app that is already there (every
/// installation after the first) `cp` writes the new programs into the old
/// files. macOS keeps a program's signature by file: the copied patter is
/// then killed when started (exit 137, "Killed: 9"; seen with two small
/// signed programs, plain and in a bundle), and a patter that is running
/// from that file at the time is working from pages that changed under
/// it. The old bundle goes first, so the new files are new files.
#[test]
fn installing_over_an_old_bundle_removes_it_first() {
    let script = std::fs::read_to_string(workspace().join("packaging/macos/make-app.sh")).unwrap();
    let advice = script.lines().find(|l| l.contains("install with:")).expect("the script says how to install");
    let (rm, cp) = (advice.find("rm -rf /Applications/Patter.app"), advice.find("cp -R"));
    assert!(rm.is_some() && cp.is_some() && rm < cp, "copies into the old bundle's files: {advice}");
}

/// A signing that fails says why: codesign's output went to `/dev/null`,
/// and with `set -e` the script just stopped, the bundle unsigned, with no
/// word.
#[test]
fn a_failed_signing_is_not_silent() {
    let script = std::fs::read_to_string(workspace().join("packaging/macos/make-app.sh")).unwrap();
    let signing: Vec<&str> = script.lines().filter(|l| l.contains("codesign ") && !l.starts_with('#')).collect();
    assert!(!signing.is_empty());
    for line in signing {
        assert!(!line.contains("/dev/null"), "what codesign says is thrown away: {line}");
    }
}

/// D-138: the icons are there at every size the desktop entry and the
/// bundle use, the entry names patter's own (it named the theme's
/// terminal), and the bundle copies its `.icns`. A PNG's width and height
/// are bytes 16 to 24.
#[test]
fn the_icons_are_patters_at_every_size() {
    let root = workspace();
    let entry = std::fs::read_to_string(root.join("packaging/linux/patter.desktop")).unwrap();
    assert!(entry.lines().any(|l| l == "Icon=patter"), "the entry names patter's icon");
    for n in [16u32, 24, 32, 48, 64, 128, 256, 512] {
        let path = root.join(format!("packaging/linux/icons/hicolor/{n}x{n}/apps/patter.png"));
        let png = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{}", path.display());
        let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        assert_eq!((size(16), size(20)), (n, n), "{}", path.display());
    }
    let icns = std::fs::read(root.join("packaging/macos/patter.icns")).unwrap();
    assert_eq!(&icns[..4], b"icns");
    let script = std::fs::read_to_string(root.join("packaging/macos/make-app.sh")).unwrap();
    assert!(script.contains("cp packaging/macos/patter.icns \"$app/Contents/Resources/patter.icns\""));
    let install = std::fs::read_to_string(root.join("packaging/linux/install.sh")).unwrap();
    assert!(install.contains("icons/hicolor") && install.contains("patter.desktop"));
}

/// D-138: X11's window icon, rows of RGBA at 16, 32 and 64 pixels: clear
/// outside the rounded square, the dark square inside, the λ light and the
/// cursor green where they are drawn.
#[test]
fn the_window_icon_is_the_lambda_prompt() {
    for n in [16usize, 32, 64] {
        let px = std::fs::read(workspace().join(format!("crates/patter/icon/patter-{n}.rgba"))).unwrap();
        assert_eq!(px.len(), n * n * 4, "{n}");
        let at = |x: f32, y: f32| {
            let (x, y) = ((x * n as f32) as usize, (y * n as f32) as usize);
            let i = (y * n + x) * 4;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(at(0.0, 0.0)[3], 0, "{n}: a corner is clear");
        assert_eq!(at(0.5, 0.15), [0x1d, 0x22, 0x2b, 255], "{n}: the square");
        assert!(at(0.33, 0.56)[..3].iter().all(|&c| c > 0xb0), "{n}: the λ's long leg: {:?}", at(0.33, 0.56));
        let cursor = at(0.6, 0.63);
        assert!(cursor[1] > cursor[0] + 30 && cursor[1] > cursor[2], "{n}: the cursor: {cursor:?}");
    }
}
