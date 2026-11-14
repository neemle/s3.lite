//! silo-pkg shim `mimedb` (owner: G5) -- github.com/pgsty/silo-pkg/v3/mimedb (db.go + resolve-db.go, v3.16.1)
//! Extension -> MIME type database: the real 1203 entry table (generated from db.go).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;

#[path = "mimedb_db.rs"]
mod db;

static DB: Lazy<HashMap<&'static str, (&'static str, bool)>> = Lazy::new(|| db::DB.iter().map(|(k, ct, c)| (*k, (*ct, *c))).collect());

/// TypeByExtension resolves the extension to its respective content-type
/// ("application/octet-stream" when unknown). Like Go only ONE leading dot is removed and the lookup is lower-cased.
pub fn TypeByExtension(ext: &str) -> String {
    // Set default to "application/octet-stream".
    let mut contentType = "application/octet-stream";
    if !ext.is_empty() {
        let e = ext.strip_prefix('.').unwrap_or(ext).to_lowercase();
        if let Some((ct, _)) = DB.get(e.as_str()) {
            contentType = ct;
        }
    }
    contentType.to_string()
}

/// DBEntry returns the (ContentType, Compressible) entry of `mimedb.DB` for an extension (no dot, exact key).
pub fn DBEntry(ext: &str) -> Option<(String, bool)> {
    DB.get(ext).map(|(ct, c)| (ct.to_string(), *c))
}
