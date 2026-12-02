//! Where the server's socket is: `$XDG_RUNTIME_DIR/pitter/<name>`, else
//! `/tmp/pitter-<uid>/<name>`. The directory is the user's alone: created
//! with mode 0700, and before any use checked to be a real directory (not a
//! link) owned by the user that nobody else can enter (the plan's section
//! 11, rule 1). The peer's uid is checked again on every connection.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The socket's name when none is given (`-L`).
pub const DEFAULT_NAME: &str = "default";

/// The directory for the user's sockets, created if missing and checked.
pub fn socket_dir() -> io::Result<PathBuf> {
    let base = match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(d) if d.is_absolute() && d.is_dir() => d.join("pitter"),
        _ => PathBuf::from(format!("/tmp/pitter-{}", patter_pty::uid())),
    };
    ensure_private_dir(&base)?;
    Ok(base)
}

/// The socket called `name` in [`socket_dir`]. A name is one path
/// component.
pub fn socket_path(name: &str) -> io::Result<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("pitter: bad socket name {name:?}")));
    }
    Ok(socket_dir()?.join(name))
}

/// Creates `dir` with mode 0700 if it is missing, then checks it.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(io::Error::new(e.kind(), format!("pitter: cannot create {}: {e}", dir.display()))),
    }
    check_private_dir(dir)
}

/// `dir` is a directory (not a link to one), owned by this user, with no
/// access for anyone else.
pub fn check_private_dir(dir: &Path) -> io::Result<()> {
    let m = std::fs::symlink_metadata(dir)?;
    let bad = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("pitter: {} {why}; it holds the sockets, so it must be yours alone", dir.display()),
        ))
    };
    if !m.file_type().is_dir() {
        return bad("is not a directory");
    }
    if m.uid() != patter_pty::uid() {
        return bad("belongs to another user");
    }
    if m.permissions().mode() & 0o077 != 0 {
        return bad("is open to other users (chmod 700 it)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pitter-paths-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_private_dir_is_made_and_accepted() {
        let d = scratch("new");
        ensure_private_dir(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        ensure_private_dir(&d).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_open_dir_or_a_link_is_refused() {
        let d = scratch("open");
        std::fs::create_dir(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_private_dir(&d).is_err(), "readable by others");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = scratch("link");
        std::os::unix::fs::symlink(&d, &link).unwrap();
        assert!(check_private_dir(&link).is_err(), "a link");
        let file = d.join("f");
        std::fs::write(&file, b"").unwrap();
        assert!(check_private_dir(&file).is_err(), "a file");
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn names_are_one_component() {
        for bad in ["", ".", "..", "a/b", "/x"] {
            assert!(socket_path(bad).is_err(), "{bad:?}");
        }
    }
}
