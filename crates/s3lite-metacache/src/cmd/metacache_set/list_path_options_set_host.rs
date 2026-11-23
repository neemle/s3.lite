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
use crate::cmd::metacache_set::list_path_options::ListPathOptions;
use crate::cmd::metacache_set::gather_results_fn::GatherResultsFn;
use crate::cmd::metacache_set::gathered_results::GatheredResults;
use crate::cmd::metacache_set::gathered_sender::GatheredSender;
use crate::cmd::metacache_set::metacache_list::{await_results, metacache_prefix_for_id};

// func init() { gob.Register(listPathOptions{}) }
// (gob registration is not applicable in Rust)

impl ListPathOptions {
// host is what the listing reads from the server: the host these options were built with, or the pre-start defaults.
    pub fn host(&self) -> &dyn MetacacheHost {
        match &self.host {
            Some(host) => host.as_ref(),
            None => &DefaultMetacacheHost,
        }
    }

pub async fn set_bucket_meta(&mut self, ctx: &Ctx) {
        // The lifecycle, versioning, object-lock (retention) and replication configuration of the bucket, from the host.
        let metadata = self.host().bucket_listing_meta(ctx, &self.bucket).await;
        self.lifecycle = metadata.lifecycle;
        self.versioning = metadata.versioning;
        self.replication = metadata.replication;
        self.retention = metadata.retention;
    }

// newMetacache constructs a new metacache from the options.
    pub fn new_metacache(&self) -> Metacache {
        Metacache {
            id: self.id.clone(),
            bucket: self.bucket.clone(),
            root: self.base_dir.clone(),
            recursive: self.recursive,
            status: SCAN_STATE_STARTED,
            error: String::new(),
            started: utc_now(),
            last_handout: utc_now(),
            last_update: utc_now(),
            ended: Timestamp::default(),
            data_version: METACACHE_STREAM_VERSION,
            filter: self.filter_prefix.clone(),
            ..Default::default()
        }
    }

pub fn debugf(&self, format: &str, data: &[&dyn std::fmt::Display]) {
        if self.host().debug_log() {
            console::debugf_(&(format.to_string() + "
"), data);
        }
    }

pub fn debugln(&self, data: &[&dyn std::fmt::Display]) {
        if self.host().debug_log() {
            console::debugln(data);
        }
    }

pub fn should_skip(&self, ctx: &Ctx, entry: &mut MetaCacheEntry) -> bool {
        if !self.include_directories && (entry.is_dir() || (!self.versioned && entry.is_object_dir() && entry.is_latest_deletemarker())) {
            return true;
        }
        if self.marker != "" && entry.name < self.marker {
            return true;
        }
        if !entry.name.starts_with(&self.prefix) {
            return true;
        }
        if self.separator != "" && entry.is_dir() && !entry.name.strip_prefix(self.prefix.as_str()).unwrap_or(&entry.name).contains(self.separator.as_str()) {
            return true;
        }
        if !self.recursive && !entry.is_in_dir(&self.prefix, &self.separator) {
            return true;
        }
        if !self.incl_deleted && entry.is_object() && entry.is_latest_deletemarker() && !entry.is_object_dir() {
            return true;
        }
        // Free versions are not versions of the object. Without other versions
        // there is nothing to list, and the entry must not count toward the limit.
        if self.incl_deleted && entry.is_object() && entry.is_all_free_versions() {
            return true;
        }
        if self.lifecycle.is_some() || self.replication.config.is_some() {
            return self.host().trigger_expiry_and_repl(ctx, self, entry);
        }
        false
    }
}

impl ListPathOptions {
// gatherResults will collect all results on the input channel and filter results according
    // to the options or to the current bucket ILM expiry rules.
    // Caller should close the channel when done.
    // The returned function will return the results once there is enough or input is closed,
    // or the context is canceled.
    pub fn gather_results(&self, ctx: &Ctx, r#in: Receiver<MetaCacheEntry>) -> GatherResultsFn {
        let (results_done, results_rx) = tokio::sync::oneshot::channel::<GatheredResults>();
        let done = Arc::new(AtomicBool::new(false));
        // Copy so we can mutate
        tokio::spawn(self.clone().collect_results(ctx.clone(), r#in, results_done, done.clone()));
        let ctx3 = ctx.clone();
        Box::new(move || Box::pin(await_results(ctx3, results_rx, done)))
    }

// collectResults filters the entries of `in` into the results that are sent on resultsDone once there are enough
    // or the input is closed.
    pub(super) async fn collect_results(
        self,
        ctx: Ctx,
        mut r#in: Receiver<MetaCacheEntry>,
        results_done: GatheredSender,
        done: Arc<AtomicBool>,
    ) {
        let mut res_ch = Some(results_done);
        let mut results = MetaCacheEntriesSorted::default();
        let mut returned = false;
        while let Some(mut entry) = r#in.recv().await {
            if returned {
                // past limit
                continue;
            }
            returned = done.load(Ordering::SeqCst);
            if returned {
                res_ch = None;
                continue;
            }
            if self.should_skip(&ctx, &mut entry) {
                // when we have not enough results, record the skipped entry
                self.record_skipped(&mut results, &entry);
                continue;
            }
            if self.limit > 0 && results.len() as i32 >= self.limit {
                // We have enough and we have more.
                // Do not return io.EOF
                let _ = res_ch.take().map(|sender| sender.send((std::mem::take(&mut results), None)));
                returned = true;
                continue;
            }
            results.entries.push(entry);
        }
        if let Some(sender) = res_ch.take()
            && ctx.err().is_none()
        {
            // Nobody wants it if ctx is done (send fails silently).
            let _ = sender.send((results, Some(anyhow::Error::new(s3lite_errkit::StreamEnd))));
        }
    }

// recordSkipped remembers the skipped entry as long as there are not enough results.
    pub(super) fn record_skipped(&self, results: &mut MetaCacheEntriesSorted, entry: &MetaCacheEntry) {
        if self.limit > 0 && (results.len() as i32) < self.limit {
            results.last_skipped_entry = entry.name.clone();
        }
    }

// findFirstPart will find the part with 0 being the first that corresponds to the marker in the options.
    // io.ErrUnexpectedEOF is returned if the place containing the marker hasn't been scanned yet.
    // io.EOF indicates the marker is beyond the end of the stream and does not exist.
    // NOTE: returns (int, error) tuple like Go.
    pub fn find_first_part(&self, file_info: &FileInfo) -> (i32, Option<Error>) {
        let mut search = self.marker.clone();
        if search == "" {
            search = self.prefix.clone();
        }
        if search == "" {
            return (0, None);
        }
        self.debugln(&[&"searching for ", &search]);
        let mut temporary = MetacacheBlock::default();
        let mut i: i32 = 0;
        loop {
            let part_key = format!("{RESERVED_METADATA_PREFIX_LOWER}-metacache-part-{i}");
            let Some(json) = file_info.metadata.get(&part_key) else {
                self.debugln(&[&"no match in metadata, waiting"]);
                return (-1, Some(anyhow::Error::new(s3lite_errkit::unexpected_eof())));
            };
            // Go: err := json.Unmarshal(...); if !ok { ... } -- the error is effectively ignored.
            if let Ok(block) = serde_json::from_str::<MetacacheBlock>(json) {
                temporary = block;
            }
            if let Some(found) = self.part_verdict(&temporary, &search, json, i) {
                return found;
            }
            self.debugln(&[&"First ", &temporary.first, &"<", &search, &" search", &i]);
            i += 1;
        }
    }

// partVerdict is the result of findFirstPart when part `i`, described by `tmp`, settles the search; None to go on.
    pub(super) fn part_verdict(&self, temporary: &MetacacheBlock, search: &String, part: &String, i: i32) -> Option<(i32, Option<Error>)> {
        if temporary.first == "" && temporary.last == "" && temporary.eos {
            return Some((0, Some(anyhow::Error::new(StorageError::FileNotFound))));
        }
        if temporary.first >= *search {
            self.debugln(&[&"First >= search", part]);
            return Some((i, None));
        }
        if temporary.last >= *search {
            self.debugln(&[&"Last >= search", part]);
            return Some((i, None));
        }
        if temporary.eos {
            self.debugln(&[&"no match, at EOS", part]);
            return Some((-3, Some(anyhow::Error::new(s3lite_errkit::StreamEnd))));
        }
        None
    }

// updateMetacacheListing will update the metacache listing.
    pub async fn update_metacache_listing(&self, cache: Metacache, rpc: &MetacachePeerRef) -> Result<Metacache> {
        rpc.update_metacache_listing(&Ctx::background(), cache).await
    }
}

impl ListPathOptions {
// objectPath returns the object path of the cache.
    pub fn object_path(&self, block: i32) -> String {
        path_join(&[&metacache_prefix_for_id(&self.bucket, &self.id), &format!("block-{block}.s2")])
    }

pub fn set_filter(&mut self) {
        if self.prefix == self.base_dir {
            // No additional prefix
            return;
        }
        // Remove basedir.
        self.filter_prefix = self.prefix.strip_prefix(self.base_dir.as_str()).unwrap_or(&self.prefix).to_string();
        // Remove leading and trailing slashes.
        self.filter_prefix = self.filter_prefix.trim_matches(|character| SLASH_PATH_SEPARATOR.contains(character)).to_string();

        if self.filter_prefix.contains(SLASH_PATH_SEPARATOR) {
            // Sanity check, should not happen.
            self.filter_prefix = String::new();
        }
    }
}
