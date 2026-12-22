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

/// Serves schema documents that are compiled into the program, such as the schemas of
/// extensions, by absolute location. A relative location is resolved against the directory of
/// the including document, and then matched as if it were absolute.
pub struct EmbeddedResolver {
    docs: &'static [(&'static str, &'static str)],
    cache: Mutex<HashMap<&'static str, Arc<XmlDocument>>>,
}

impl EmbeddedResolver {
    /// `docs` holds pairs of an absolute location and the text of the document.
    pub fn new(docs: &'static [(&'static str, &'static str)]) -> Self {
        EmbeddedResolver { docs, cache: Mutex::default() }
    }
}

impl SchemaResolver for EmbeddedResolver {
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        let loc = location.strip_prefix("file:").unwrap_or(location);
        let mut candidates = Vec::new();
        if !loc.starts_with('/')
            && let Some((dir, _)) = base.and_then(|b| b.rsplit_once('/'))
        {
            candidates.push(format!("{dir}/{loc}"));
        }
        candidates.push(loc.to_string());
        let (path, text) = candidates
            .iter()
            .find_map(|c| self.docs.iter().find(|(p, _)| p.trim_start_matches('/') == c.trim_start_matches('/')))
            .ok_or_else(|| format!("Unable to resolve schema location '{location}'"))?;
        if let Some(d) = self.cache.lock().unwrap().get(path) {
            return Ok(d.clone());
        }
        let doc = Arc::new(crate::reader::read_document(text, path)?);
        self.cache.lock().unwrap().insert(path, doc.clone());
        Ok(doc)
    }
}

/// Tries several resolvers in order. When all of them fail, it reports the error of the first
/// one, so that an error in a document that the first resolver found is not hidden.
pub struct ChainResolver<'a>(pub Vec<&'a dyn SchemaResolver>);

impl SchemaResolver for ChainResolver<'_> {
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        let mut first = None;
        for r in &self.0 {
            match r.resolve(location, base) {
                Ok(d) => return Ok(d),
                Err(e) => _ = first.get_or_insert(e),
            }
        }
        Err(first.unwrap_or_else(|| format!("Unable to resolve schema location '{location}'")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCS: &[(&str, &str)] = &[("/a/b.xsd", "<schema/>")];

    #[test]
    fn embedded_documents_by_absolute_location() {
        let r = EmbeddedResolver::new(DOCS);
        assert_eq!(r.resolve("/a/b.xsd", None).unwrap().root.name.local, "schema");
        assert!(Arc::ptr_eq(&r.resolve("a/b.xsd", Some("x.xsd")).unwrap(), &r.resolve("/a/b.xsd", None).unwrap()));
        assert!(r.resolve("/a/c.xsd", None).is_err());
        // A relative location next to an embedded document.
        assert!(Arc::ptr_eq(&r.resolve("b.xsd", Some("/a/x.xsd")).unwrap(), &r.resolve("/a/b.xsd", None).unwrap()));
    }

    #[test]
    fn chain_reports_the_first_error() {
        let files = MemoryResolver::new();
        let embedded = EmbeddedResolver::new(DOCS);
        let chain = ChainResolver(vec![&files, &embedded]);
        assert!(chain.resolve("/a/b.xsd", None).is_ok());
        assert_eq!(chain.resolve("c.xsd", None).unwrap_err(), files.resolve("c.xsd", None).unwrap_err());
    }
}
