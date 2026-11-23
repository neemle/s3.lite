use s3lite_time::Timestamp;
use crate::cmd::metacache::{Metacache, SCAN_STATE_STARTED};
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use crate::cmd::metacache_stream::{
    METACACHE_STREAM_VERSION, MetacacheBlock, MetacacheReader, ReadFilter, new_metacache_reader,
};
use crate::host::{DefaultMetacacheHost, MetacacheHost};
use crate::peer::MetacachePeerRef;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, versioning};
use crate::internal::bucket::object::lock;
use crate::pkg::console;
use futures::future::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc::Receiver;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::erasure::WalkDirOptions;
use anyhow::anyhow;

// RawRound is what one round over the readers found.
#[derive(Default)]
pub(super) struct RawRound {
    // current is the smallest entry of the round.
    pub(super) current: MetaCacheEntry,
    pub(super) at_eof: i32,
    pub(super) fnf: i32,
    pub(super) vnf: i32,
    pub(super) has_err: i32,
    pub(super) agree: i32,
}

impl RawRound {
// place adds the entry of reader i to the round.
    pub(super) fn place(&mut self, top: &mut MetaCacheEntries, i: usize, mut entry: MetaCacheEntry) {
        // If no current, add it.
        if self.current.name == "" {
            top[i] = entry.clone();
            self.current = entry;
            self.agree += 1;
            return;
        }
        // If exact match, we agree.
        let (_, ok) = self.current.matches(&mut entry, true);
        if ok {
            top[i] = entry;
            self.agree += 1;
            return;
        }
        // If only the name matches we didn't agree, but add it for resolution.
        if entry.name == self.current.name {
            top[i] = entry;
            return;
        }
        // We got different entries
        if entry.name > self.current.name {
            return;
        }
        // We got a new, better current.
        // Clear existing entries.
        for slot in top.0[..i].iter_mut() {
            *slot = MetaCacheEntry::default();
        }
        self.agree = 1;
        self.current = entry.clone();
        top[i] = entry;
    }

// recordPeekError counts the error of reader i; real errors are kept in `slot` (the error of that reader).
    pub(super) fn record_peek_error(&mut self, err: Error, drive: &Option<Arc<dyn StorageAPI>>, slot: &mut Option<Error>) {
        if s3lite_errkit::is_stream_end(&err) {
            self.at_eof += 1;
            return;
        }
        let es = err.to_string();
        if es == StorageError::FileNotFound.to_string() {
            self.at_eof += 1;
            self.fnf += 1;
            return;
        }
        if es == StorageError::VolumeNotFound.to_string() {
            self.at_eof += 1;
            self.fnf += 1;
            self.vnf += 1;
            return;
        }
        self.has_err += 1;
        let dstr = match drive {
            Some(disk) => disk.string(),
            None => "<nil>".to_string(),
        };
        *slot = Some(anyhow!("drive: {dstr} returned err: {err}"));
    }
}
