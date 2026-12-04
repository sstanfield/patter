//! A file mapped into memory, read-only (D-139): a font file's pages are
//! read from disk as they are used and given back under memory pressure,
//! not copied whole into the heap. Apple Color Emoji is 188 MB, of which a
//! terminal reads the few megabytes of one strike's glyphs.
//!
//! The mapping is private and read-only: nothing in this process can write
//! through it. What no mapping can rule out is another process making the
//! file shorter while it is mapped: a read of a page past the new end then
//! raises SIGBUS. Font files are not cut short in place (installers and
//! package managers write a new file and rename it over the old, which
//! leaves the mapped one whole), and every other terminal and toolkit that
//! maps fonts (CoreText, FreeType through fontconfig) takes the same risk.

use std::fs::File;
use std::io;
use std::path::Path;

/// The bytes of a file: mapped where the system maps files, read into
/// memory elsewhere or when the file cannot be mapped (an empty file, a
/// pipe, a file system that does not map).
pub struct MappedFile {
    inner: Inner,
}

enum Inner {
    #[cfg(unix)]
    Mapped {
        ptr: *const u8,
        len: usize,
    },
    Read(Vec<u8>),
}

// SAFETY: a `Mapped` region is private, read-only and never written or
// moved by this process; its only owner unmaps it on drop, on whichever
// thread that is.
unsafe impl Send for MappedFile {}
// SAFETY: reading the region from several threads at once is reading
// shared, immutable memory (see `Send`).
unsafe impl Sync for MappedFile {}

impl MappedFile {
    /// Maps the file at `path` (see the module docs for what that means).
    pub fn open(path: impl AsRef<Path>) -> io::Result<MappedFile> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let len = usize::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "file too big"))?;
        #[cfg(unix)]
        if len > 0
            && let Some(ptr) = map(&file, len)
        {
            return Ok(MappedFile { inner: Inner::Mapped { ptr, len } });
        }
        let mut bytes = Vec::with_capacity(len);
        io::Read::read_to_end(&mut &file, &mut bytes)?;
        Ok(MappedFile { inner: Inner::Read(bytes) })
    }

    /// The file's bytes as they were when it was opened.
    pub fn bytes(&self) -> &[u8] {
        match &self.inner {
            // SAFETY: `ptr` is a live mapping of `len` readable bytes until
            // `self` is dropped, and the returned slice borrows `self`.
            #[cfg(unix)]
            Inner::Mapped { ptr, len } => unsafe { std::slice::from_raw_parts(*ptr, *len) },
            Inner::Read(v) => v,
        }
    }

    /// True if the bytes are a mapping, not a copy (tests).
    pub fn is_mapped(&self) -> bool {
        #[cfg(unix)]
        if let Inner::Mapped { .. } = self.inner {
            return true;
        }
        false
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        self.bytes()
    }
}

impl std::fmt::Debug for MappedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MappedFile({} bytes, mapped: {})", self.bytes().len(), self.is_mapped())
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Inner::Mapped { ptr, len } = self.inner {
            // SAFETY: the region was mapped by `map` with this length and
            // nothing borrows it any more (`bytes` borrows `self`).
            unsafe { libc::munmap(ptr as *mut libc::c_void, len) };
        }
    }
}

/// A private, read-only mapping of the first `len` bytes of `file`, or
/// `None` if the system refuses (the caller reads the file instead).
#[cfg(unix)]
fn map(file: &File, len: usize) -> Option<*const u8> {
    use std::os::fd::AsRawFd;
    // SAFETY: a new mapping chosen by the kernel (address null), of a file
    // descriptor that is open for the call; the mapping outlives the
    // descriptor, as POSIX says. The result is checked before use.
    let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    (ptr != libc::MAP_FAILED && !ptr.is_null()).then_some(ptr as *const u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("patter-map-{}-{name}", std::process::id()));
        std::fs::write(&dir, bytes).unwrap();
        dir
    }

    #[test]
    fn a_file_reads_as_its_bytes_and_is_mapped_on_unix() {
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
        let path = temp("big", &bytes);
        let m = MappedFile::open(&path).unwrap();
        assert_eq!(m.bytes(), &bytes[..]);
        assert_eq!(m.is_mapped(), cfg!(unix));
        // Shared between threads, read from each.
        let m = std::sync::Arc::new(m);
        let sums: Vec<u64> = (0..4)
            .map(|_| {
                let m = m.clone();
                std::thread::spawn(move || m.bytes().iter().map(|&b| u64::from(b)).sum()).join().unwrap()
            })
            .collect();
        assert!(sums.windows(2).all(|w| w[0] == w[1]));
        // Replaced by a rename (as installers do): the mapping keeps the old file.
        let new = temp("new", b"short");
        std::fs::rename(&new, &path).unwrap();
        assert_eq!(m.bytes(), &bytes[..]);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(m.bytes().len(), bytes.len());
    }

    #[test]
    fn an_empty_file_and_a_missing_one() {
        let path = temp("empty", b"");
        let m = MappedFile::open(&path).unwrap();
        assert!(m.bytes().is_empty() && !m.is_mapped());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(MappedFile::open(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
