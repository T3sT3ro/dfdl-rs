use crate::reader::read_document_from;
use dfdl_core::ports::SchemaResolver;
use dfdl_core::xml::XmlDocument;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Resolves schema locations on the file system.
///
/// A relative location is resolved against the directory of the including document. An
/// absolute location such as `/org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd` is tried
/// as a path and then against each resource root, like a Java classpath resource. As in
/// Daffodil, a relative location that is not found next to the base document is also tried
/// against the resource roots.
#[derive(Default)]
pub struct FileResolver {
    roots: Vec<PathBuf>,
    cache: Mutex<HashMap<PathBuf, Arc<XmlDocument>>>,
}

impl FileResolver {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        FileResolver { roots, cache: Mutex::default() }
    }

    /// Finds the file for a location without loading it.
    pub fn locate(&self, location: &str, base: Option<&str>) -> Option<PathBuf> {
        let loc = location.strip_prefix("file:").unwrap_or(location);
        let mut candidates = Vec::new();
        if let Some(rel) = loc.strip_prefix('/') {
            candidates.push(PathBuf::from(loc));
            for r in &self.roots {
                candidates.push(r.join(rel));
            }
        } else {
            if let Some(dir) = base.map(Path::new).and_then(Path::parent) {
                candidates.push(dir.join(loc));
            }
            candidates.push(PathBuf::from(loc));
            for r in &self.roots {
                candidates.push(r.join(loc));
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }
}

impl SchemaResolver for FileResolver {
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        let path =
            self.locate(location, base).ok_or_else(|| format!("Unable to resolve schema location '{location}'"))?;
        let path = path.canonicalize().unwrap_or(path);
        if let Some(d) = self.cache.lock().unwrap().get(&path) {
            return Ok(d.clone());
        }
        let doc = Arc::new(read_document_from(&path)?);
        self.cache.lock().unwrap().insert(path, doc.clone());
        Ok(doc)
    }
}

/// Serves documents that are held in memory, keyed by their URI.
#[derive(Default)]
pub struct MemoryResolver {
    docs: HashMap<String, Arc<XmlDocument>>,
}

impl MemoryResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, doc: XmlDocument) -> Arc<XmlDocument> {
        let d = Arc::new(doc);
        self.docs.insert(d.uri.to_string(), d.clone());
        d
    }
}

impl SchemaResolver for MemoryResolver {
    fn resolve(&self, location: &str, _base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        self.docs.get(location).cloned().ok_or_else(|| format!("No in-memory schema '{location}'"))
    }
}

/// Tries several resolvers in order.
pub struct ChainResolver<'a>(pub Vec<&'a dyn SchemaResolver>);

impl SchemaResolver for ChainResolver<'_> {
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        let mut last = String::new();
        for r in &self.0 {
            match r.resolve(location, base) {
                Ok(d) => return Ok(d),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}
