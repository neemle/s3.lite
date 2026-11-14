//! vendor shim `loads` (owner: G4) -- stand-in for github.com/go-openapi/loads.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Document represents a swagger spec document.
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub raw: Vec<u8>,
    pub orig: Vec<u8>,
    pub specification: Option<serde_json::Value>,
}

impl Document {
    /// Spec returns the swagger spec object model.
    pub fn Spec(&self) -> Option<&serde_json::Value> {
        self.specification.as_ref()
    }

    /// Raw returns the raw swagger spec as json bytes.
    pub fn Raw(&self) -> Vec<u8> {
        self.raw.clone()
    }

    /// OrigSpec yields the original spec.
    pub fn OrigSpec(&self) -> Option<&serde_json::Value> {
        self.specification.as_ref()
    }

    /// Host returns the host of the spec, if any.
    pub fn Host(&self) -> String {
        self.specification
            .as_ref()
            .and_then(|s| s.get("host"))
            .and_then(|h| h.as_str())
            .unwrap_or("")
            .to_string()
    }

    /// BasePath returns the base path of the spec, if any.
    pub fn BasePath(&self) -> String {
        self.specification
            .as_ref()
            .and_then(|s| s.get("basePath"))
            .and_then(|h| h.as_str())
            .unwrap_or("")
            .to_string()
    }
}

/// Embedded returns a Document based on embedded specs. No analysis is required.
pub fn Embedded(orig: impl AsRef<[u8]>, flat: impl AsRef<[u8]>) -> Result<Document> {
    let orig = orig.as_ref();
    let flat = flat.as_ref();
    let specification: Option<serde_json::Value> = if flat.is_empty() {
        None
    } else {
        Some(serde_json::from_slice(flat)?)
    };
    Ok(Document { raw: flat.to_vec(), orig: orig.to_vec(), specification })
}

/// Spec loads a new spec document from a local or remote path.
pub fn Spec(path: &str) -> Result<Document> {
    let b = std::fs::read(path)?;
    Embedded(&b, &b)
}

/// Analyzed creates a new analyzed spec document for a root json.RawMessage.
pub fn Analyzed(data: &[u8], version: &str) -> Result<Document> {
    Embedded(data, data)
}
