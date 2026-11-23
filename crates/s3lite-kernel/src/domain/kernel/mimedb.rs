//! pkg shim `mimedb` (owner: G5) -- pkg/mimedb (db.go + resolve-db.go, v3.16.1)
//! Extension -> MIME type database: the real 1203 entry table (generated from db.go).
#![warn(unused_must_use)]
use std::collections::HashMap;
use base64::Engine as _;
use std::sync::LazyLock;

#[path = "mimedb_db.rs"]
mod db;

static DB: LazyLock<HashMap<&'static str, (&'static str, bool)>> = LazyLock::new(|| db::DB.iter().map(|(k, ct, compressible)| (*k, (*ct, *compressible))).collect());

/// TypeByExtension resolves the extension to its respective content-type
/// ("application/octet-stream" when unknown). Like Go only ONE leading dot is removed and the lookup is lower-cased.
pub fn type_by_extension(ext: &str) -> String {
    // Set default to "application/octet-stream".
    let mut content_type = "application/octet-stream";
    if !ext.is_empty() {
        let extension = ext.strip_prefix('.').unwrap_or(ext).to_lowercase();
        if let Some((ct, _)) = DB.get(extension.as_str()) {
            content_type = ct;
        }
    }
    content_type.to_string()
}
