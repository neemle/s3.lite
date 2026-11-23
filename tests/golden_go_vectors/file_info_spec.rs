use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use indexmap::IndexMap;
use std::collections::HashMap;

/// The arguments of one FileInfo of the container vectors.
pub(super) struct FileInfoSpec<'a> {
    pub(super) version_id: &'a str,
    pub(super) data_dir: &'a str,
    pub(super) size: i64,
    pub(super) mod_time: Timestamp,
    pub(super) data: Option<&'a [u8]>,
    pub(super) parts: Vec<ObjectPartInfo>,
    pub(super) meta: (&'a str, &'a str),
}

impl FileInfoSpec<'_> {
pub(super) fn build(self) -> FileInfo {
        FileInfo {
            volume: "bucket".into(),
            name: "obj".into(),
            version_id: if self.version_id == "null" { String::new() } else { self.version_id.into() },
            data_dir: self.data_dir.into(),
            mod_time: self.mod_time,
            size: self.size,
            metadata: HashMap::from([(self.meta.0.to_string(), self.meta.1.to_string())]),
            parts: self.parts,
            data: self.data.map(<[u8]>::to_vec),
            erasure: ErasureInfo { algorithm: "ReedSolomon".into(), data_blocks: 2, parity_blocks: 2, block_size: 1048576, index: 1, distribution: vec![1, 2, 3, 4], checksums: vec![] },
            ..Default::default()
        }
    }
}
