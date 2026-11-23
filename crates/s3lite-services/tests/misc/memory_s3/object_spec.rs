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
}
