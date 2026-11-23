use s3lite_msgp as msgp;
use s3lite_s2 as s2;
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_types::cmd::{meta_data_pool_get, meta_data_pool_put};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{Receiver, Sender};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use futures::future::BoxFuture;

// ReadFilter selects the entries `metacacheReader::readN` returns.
#[derive(Clone, Copy)]
pub struct ReadFilter<'a> {
    pub incl_deleted: bool,
    pub incl_dirs: bool,
    pub incl_versions: bool,
    pub prefix: &'a str,
}

impl ReadFilter<'_> {
// keepsCurrent reports whether the entry that was peeked is returned (it is known to have the prefix).
    pub(super) fn keeps_current(&self, current: &mut MetaCacheEntry) -> bool {
        let deleted_ok = self.incl_deleted || !current.is_latest_deletemarker();
        deleted_ok && (self.incl_dirs || current.is_object())
    }

// keeps reports whether the entry is returned.
    pub(super) fn keeps(&self, metadata: &mut MetaCacheEntry) -> bool {
        let hidden_dir = metadata.is_dir() || (!self.incl_versions && metadata.is_object_dir() && metadata.is_latest_deletemarker());
        if !self.incl_dirs && hidden_dir {
            return false;
        }
        self.incl_deleted || !(metadata.is_latest_deletemarker() && !metadata.is_object_dir())
    }
}
