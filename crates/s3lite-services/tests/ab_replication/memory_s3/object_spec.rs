use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::stored_version::StoredVersion;

/// What a test stores: the builder of a [`StoredVersion`].
pub struct ObjectSpec(pub(super) StoredVersion);

impl ObjectSpec {
pub fn new(data: &[u8]) -> ObjectSpec {
        ObjectSpec(StoredVersion { parts: vec![data.to_vec()], content_type: "application/octet-stream".into(), modified_unix: 1_700_000_000, ..Default::default() })
    }

/// A multipart object: the ETag names the number of parts and a read by part number returns that part.
    pub fn multipart(parts: &[&[u8]]) -> ObjectSpec {
        ObjectSpec(StoredVersion { parts: parts.iter().map(|part| part.to_vec()).collect(), content_type: "application/octet-stream".into(), modified_unix: 1_700_000_000, ..Default::default() })
    }

pub fn delete_marker() -> ObjectSpec {
        ObjectSpec(StoredVersion { delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() })
    }

pub fn version(mut self, version_id: &str) -> ObjectSpec {
        self.0.version_id = version_id.to_string();
        self
    }

pub fn header(mut self, name: &str, value: &str) -> ObjectSpec {
        self.0.headers.push((name.to_ascii_lowercase(), value.to_string()));
        self
    }

pub fn tags(mut self, encoded: &str) -> ObjectSpec {
        self.0.tags = encoded.to_string();
        self
    }

pub fn content_type(mut self, content_type: &str) -> ObjectSpec {
        self.0.content_type = content_type.to_string();
        self
    }

pub fn etag(mut self, etag: &str) -> ObjectSpec {
        self.0.etag_override = Some(etag.to_string());
        self
    }

pub fn modified(mut self, unix_seconds: i64) -> ObjectSpec {
        self.0.modified_unix = unix_seconds;
        self
    }
}
