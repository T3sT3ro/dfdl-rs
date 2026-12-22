//! The blob store of the test runner.

use dfdl::{BlobStore, FileBlobs};
use std::path::PathBuf;
use std::sync::Mutex;

/// The URIs of parsed blobs start with this; the number of the blob follows.
const PARSED: &str = "dfdl-test-blob:";

/// Parsed blobs stay in memory. Other URIs name files, and relative URIs are relative to the
/// resource directories of the tests, as in the expected infosets of Daffodil's tests.
pub struct TestBlobs {
    parsed: Mutex<Vec<Vec<u8>>>,
    files: FileBlobs,
}

impl TestBlobs {
    pub fn new(resource_roots: Vec<PathBuf>) -> Self {
        // Parsed blobs are never written to this directory.
        let files = FileBlobs::new(std::env::temp_dir()).with_bases(resource_roots);
        TestBlobs { parsed: Mutex::default(), files }
    }
}

impl BlobStore for TestBlobs {
    fn store(&self, data: &[u8]) -> Result<String, String> {
        let mut parsed = self.parsed.lock().unwrap();
        parsed.push(data.to_vec());
        Ok(format!("{PARSED}{}", parsed.len() - 1))
    }

    fn load(&self, uri: &str) -> Result<Vec<u8>, String> {
        match uri.strip_prefix(PARSED).and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => self.parsed.lock().unwrap().get(n).cloned().ok_or_else(|| format!("No blob {uri}")),
            None => self.files.load(uri),
        }
    }
}
