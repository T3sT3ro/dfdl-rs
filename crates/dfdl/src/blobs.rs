//! A blob store that keeps the data of blobs in files.

use dfdl_core::ports::BlobStore;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Keeps the data of blobs in files. Parsing writes each blob to a new file in a directory,
/// and the infoset holds a `file:` URI of the file. Unparsing reads `file:` URIs, and relative
/// URIs against the base directories.
#[derive(Debug)]
pub struct FileBlobs {
    dir: PathBuf,
    bases: Vec<PathBuf>,
    next: AtomicU64,
}

impl FileBlobs {
    /// A store that writes blobs to `dir`, which is created when the first blob is stored.
    /// Relative URIs are relative to the current directory.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        FileBlobs { dir: dir.into(), bases: Vec::new(), next: AtomicU64::new(0) }
    }

    /// Reads relative URIs against these directories, in order, instead of the current
    /// directory.
    pub fn with_bases(mut self, bases: Vec<PathBuf>) -> Self {
        self.bases = bases;
        self
    }

    /// The file that a URI names.
    pub fn path_of(&self, uri: &str) -> Result<PathBuf, String> {
        if let Some((i, c)) = uri.char_indices().find(|(_, c)| !is_uri_char(*c)) {
            return Err(format!("Illegal character '{c}' at index {i} in the blob URI '{uri}'"));
        }
        let scheme = uri.split_once(':').map(|(s, _)| s).filter(|s| is_scheme(s));
        let path = match scheme {
            Some(s) if s.eq_ignore_ascii_case("file") => {
                let rest = &uri[s.len() + 1..];
                // file:///a, file://localhost/a and file:/a name the same file.
                let rest = match rest.strip_prefix("//") {
                    Some(r) => &r[r.find('/').unwrap_or(r.len())..],
                    None => rest,
                };
                PathBuf::from(decode(rest).ok_or_else(|| format!("Invalid escape in the blob URI '{uri}'"))?)
            }
            Some(_) => return Err(format!("Blob URI must be a file URI, but it is '{uri}'")),
            None => {
                let rel = PathBuf::from(decode(uri).ok_or_else(|| format!("Invalid escape in the blob URI '{uri}'"))?);
                self.bases.iter().map(|b| b.join(&rel)).find(|p| p.exists()).unwrap_or(rel)
            }
        };
        Ok(path)
    }
}

impl BlobStore for FileBlobs {
    fn store(&self, data: &[u8]) -> Result<String, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        loop {
            let n = self.next.fetch_add(1, Ordering::Relaxed);
            let path = self.dir.join(format!("blob-{}-{n}.bin", std::process::id()));
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    std::io::Write::write_all(&mut f, data).map_err(|e| format!("{}: {e}", path.display()))?;
                    return Ok(file_uri(&std::path::absolute(&path).unwrap_or(path)));
                }
                // A file of an earlier run with the same process id.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }

    fn load(&self, uri: &str) -> Result<Vec<u8>, String> {
        let path = self.path_of(uri)?;
        std::fs::read(&path).map_err(|e| format!("Unable to open blob for reading: {uri} ({e})"))
    }
}

/// The `file:` URI of an absolute path.
fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    let text = path.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// Characters that may appear in a URI (RFC 3986), including `%` of escapes.
fn is_uri_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c)
}

fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        // A Windows drive letter is not a scheme.
        && s.len() > 1
}

/// Decodes the `%XX` escapes of a URI path.
fn decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_loads_blobs() {
        let dir = std::env::temp_dir().join(format!("dfdl-blobs-test-{}", std::process::id()));
        let blobs = FileBlobs::new(&dir);
        let uri = blobs.store(b"\x01\x02 data").unwrap();
        assert!(uri.starts_with("file:///"), "{uri}");
        assert_eq!(blobs.load(&uri).unwrap(), b"\x01\x02 data");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn uris() {
        let blobs = FileBlobs::new("unused").with_bases(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))]);
        assert_eq!(blobs.path_of("file:/a%20b").unwrap(), PathBuf::from("/a b"));
        assert_eq!(blobs.path_of("file://localhost/a").unwrap(), PathBuf::from("/a"));
        assert_eq!(blobs.path_of("Cargo.toml").unwrap(), PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
        assert!(blobs.path_of("http://x/y").unwrap_err().contains("must be a file URI"));
        assert!(blobs.path_of("this isn't a URI").unwrap_err().contains("Illegal character ' ' at index 4"));
        assert!(blobs.load("file:/this/file/does/not/exist").unwrap_err().contains("Unable to open blob for reading"));
    }
}
