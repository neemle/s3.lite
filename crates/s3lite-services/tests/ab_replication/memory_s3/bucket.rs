use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::stored_version::StoredVersion;

#[derive(Default)]
pub(super) struct Bucket {
    pub(super) versioned: bool,
    /// Per key, the versions newest first.
    pub(super) objects: BTreeMap<String, Vec<StoredVersion>>,
}
