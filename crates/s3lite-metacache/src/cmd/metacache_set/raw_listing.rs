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
use crate::cmd::metacache_set::list_path_raw_options::ListPathRawOptions;
use crate::cmd::metacache_set::raw_round::RawRound;

// RawListing is the state of one `listPathRaw` run.
pub(super) struct RawListing {
    pub(super) opts: ListPathRawOptions,
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) readers: Vec<MetacacheReader>,
    // topEntries is the entry of every reader that takes part in the current round.
    pub(super) top_entries: MetaCacheEntries,
    pub(super) errs: Vec<Option<Error>>,
}

impl RawListing {
pub(super) async fn run(&mut self, ctx: &Ctx) -> Result<()> {
        loop {
            let round = self.scan_round(ctx)?;
            self.check_quorum(&round)?;

            // Break if all at EOF or error.
            if round.at_eof + round.has_err == self.readers.len() as i32 {
                return self.end_of_listing(&round);
            }
            self.deliver(round).await;
        }
    }

// endOfListing ends the listing when all readers are at EOF or failed.
    fn end_of_listing(&mut self, round: &RawRound) -> Result<()> {
        if round.has_err > 0 {
            self.report_finished();
        }
        Ok(())
    }

// reportFinished tells the finished callback about the errors of the readers.
    fn report_finished(&mut self) {
        if let Some(finished) = self.opts.finished.as_mut() {
            finished(&self.errs);
        }
    }

// scanRound gets the top entry from each reader.
    fn scan_round(&mut self, ctx: &Ctx) -> Result<RawRound> {
        for slot in self.top_entries.0.iter_mut() {
            *slot = MetaCacheEntry::default();
        }
        if ctx.is_cancelled() {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)));
        }
        let mut round = RawRound::default();
        for i in 0..self.readers.len() {
            if self.errs[i].is_some() {
                round.has_err += 1;
                continue;
            }
            let reader = &mut self.readers[i];
            match s3lite_rt::blocking(|| reader.peek()) {
                Ok(entry) => round.place(&mut self.top_entries, i, entry),
                Err(err) => round.record_peek_error(err, &self.disks[i], &mut self.errs[i]),
            }
        }
        Ok(round)
    }

// checkQuorum fails when too many readers have no such volume or file, or failed.
    fn check_quorum(&mut self, round: &RawRound) -> Result<()> {
        let min_disks = self.opts.min_disks;
        // Since minDisks is set to quorum, we return if we have enough.
        if round.vnf > 0 && round.vnf >= self.readers.len() as i32 - min_disks {
            return Err(anyhow::Error::new(StorageError::VolumeNotFound));
        }
        // Since minDisks is set to quorum, we return if we have enough.
        if round.fnf > 0 && round.fnf >= self.readers.len() as i32 - min_disks {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }

        // Stop if we exceed number of bad disks.
        if round.has_err > 0 && round.has_err + round.fnf > self.disks.len() as i32 - min_disks {
            self.report_finished();
            // errors.Join(errs...)
            let errs = self.errs.iter().flatten();
            let joined: Vec<String> = errs.map(std::string::ToString::to_string).collect();
            return Err(anyhow!("{}", joined.join("\n")));
        }
        Ok(())
    }

// deliver hands the round to the callbacks and skips the entries used.
    async fn deliver(&mut self, round: RawRound) {
        if round.agree == self.readers.len() as i32 {
            // Everybody agreed
            for reader in self.readers.iter_mut() {
                let _ = s3lite_rt::blocking(|| reader.skip(1));
            }
            if let Some(agreed) = self.opts.agreed.as_mut() {
                agreed(round.current).await;
            }
            return;
        }
        if let Some(partial) = self.opts.partial.as_mut() {
            partial(&mut self.top_entries, &self.errs).await;
        }
        // Skip the inputs we used.
        for (i, reader) in self.readers.iter_mut().enumerate() {
            if self.top_entries[i].name != "" {
                let _ = s3lite_rt::blocking(|| reader.skip(1));
            }
        }
    }
}
