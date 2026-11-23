use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::decode_percent::fingerprint;

/// A version of an object: its data (as parts for a multipart object) and what a read reports about it.
#[derive(Debug, Clone, Default)]
pub struct StoredVersion {
    pub version_id: String,
    pub parts: Vec<Vec<u8>>,
    pub delete_marker: bool,
    pub content_type: String,
    /// Response headers of the version (`x-amz-meta-*`, `x-amz-object-lock-*`, `content-encoding`, ...).
    pub headers: Vec<(String, String)>,
    /// The tags as the encoded text `a=b&c=d`.
    pub tags: String,
    pub modified_unix: i64,
    /// An ETag to report instead of the fingerprint of the data.
    pub etag_override: Option<String>,
}

impl StoredVersion {
pub fn data(&self) -> Vec<u8> {
        self.parts.concat()
    }

pub fn etag(&self) -> String {
        if let Some(etag) = &self.etag_override {
            return etag.clone();
        }
        let digest = fingerprint(&self.data());
        if self.parts.len() > 1 { format!("{digest}-{}", self.parts.len()) } else { digest }
    }
}
