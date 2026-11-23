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
use crate::cmd::metacache_set::gathered_results::GatheredResults;
use crate::cmd::metacache_set::gathered_receiver::GatheredReceiver;
use crate::cmd::metacache_set::constants::METACACHE_PREFIX;
use crate::cmd::metacache_set::list_path_raw_options::ListPathRawOptions;
use crate::cmd::metacache_set::disk::Disk;
use crate::cmd::metacache_set::pipe_writer::PipeWriter;
use crate::cmd::metacache_set::fallback_disks::FallbackDisks;
use crate::cmd::metacache_set::raw_listing::RawListing;

// awaitResults waits for the gathered results, or for the context to end.
pub(super) async fn await_results(ctx: Ctx, mut results_rx: GatheredReceiver, done: Arc<AtomicBool>) -> GatheredResults {
    let ctx_err = || anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled));
    let canceled = || (MetaCacheEntriesSorted::default(), Some(ctx_err()));
    tokio::select! {
        _ = ctx.cancelled() => {
            done.store(true, Ordering::SeqCst);
            canceled()
        }
        received = &mut results_rx => received.unwrap_or_else(|_| canceled()),
    }
}

pub fn get_metacache_block_info(file_info: &FileInfo, block: i32) -> Result<MetacacheBlock> {
    let part_key = format!("{RESERVED_METADATA_PREFIX_LOWER}-metacache-part-{block}");
    let Some(json) = file_info.metadata.get(&part_key) else { return Err(anyhow::Error::new(s3lite_errkit::unexpected_eof())) };
    Ok(serde_json::from_str::<MetacacheBlock>(json)?)
}

pub fn metacache_prefix_for_id(bucket: &str, id: &str) -> String {
    path_join(&[BUCKET_META_PREFIX, bucket, METACACHE_PREFIX, id])
}

// listsEntry reports whether `metacacheReader::filter` lists the entry of a non-recursive listing.
pub(super) fn lists_entry(options: &ListPathOptions, entry: &mut MetaCacheEntry) -> bool {
    let hidden_dir = entry.is_dir() || (!options.versioned && entry.is_object_dir() && entry.is_latest_deletemarker());
    if !options.include_directories && hidden_dir {
        return false;
    }
    if !entry.is_in_dir(&options.prefix, &options.separator) {
        return false;
    }
    if !options.incl_deleted && entry.is_object() && entry.is_latest_deletemarker() && !entry.is_object_dir() {
        return false;
    }
    options.incl_deleted || !entry.is_all_free_versions()
}

// (streamState, the closure state of streamMetadataParts, moved to the root with the erasureObjects half of this file.)

// listPathRaw will list a path on the provided drives.
// See listPathRawOptions on how results are delivered.
// Directories are always returned.
// Cache will be bypassed.
// Context cancellation will be respected but may take a while to effectuate.
pub async fn list_path_raw(ctx: &Ctx, options: ListPathRawOptions) -> Result<()> {
    if options.disks.is_empty() {
        return Err(anyhow!("listPathRaw: 0 drives provided"));
    }

    // Cancel upstream if we finish before we expect.
    let ctx = ctx.child();
    let result = list_path_raw_inner(&ctx, options).await;
    // defer cancel()
    ctx.cancel();
    result
}

pub(super) async fn list_path_raw_inner(ctx: &Ctx, options: ListPathRawOptions) -> Result<()> {
    let disks = options.disks.clone();

    // Keep track of fallback disks
    let fds: FallbackDisks = Arc::new(std::sync::Mutex::new(options.fallback_disks.clone()));
    let readers = spawn_walkers(ctx, &options, &disks, &fds);
    let top_entries = MetaCacheEntries(vec![MetaCacheEntry::default(); readers.len()]);
    let errs: Vec<Option<Error>> = (0..readers.len()).map(|_| None).collect();
    let mut listing = RawListing { opts: options, disks, readers, top_entries, errs };
    let ret = listing.run(ctx).await;
    // defer: for _, r := range readers { r.Close() }
    for reader in listing.readers.iter_mut() {
        let _ = reader.close();
    }
    ret
}

// fallback (closure in Go) grabs an online fallback disk after a storage error.
fn fallback(fds: &FallbackDisks, err: &Option<Error>) -> Option<Arc<dyn StorageAPI>> {
    // Either no more disks for fallback or
    // not a storage error.
    let err = err.as_ref()?;
    s3lite_errkit::find::<_, StorageError>(&err)?;
    // Attempt to grab a fallback disk
    let mut guard = fds.lock().unwrap();
    while !guard.is_empty() {
        // Grab a fallback disk
        let fd = guard.remove(0);
        if let Some(fd) = fd
            && fd.is_online()
        {
            return Some(fd);
        }
    }
    None
}

// spawnWalkers starts a walk of every disk and returns the readers of their listings.
fn spawn_walkers(ctx: &Ctx, options: &ListPathRawOptions, disks: &[Disk], fds: &FallbackDisks) -> Vec<MetacacheReader> {
    let mut readers: Vec<MetacacheReader> = Vec::with_capacity(disks.len());
    for disk in disks {
        // Dropping the reader closes the pipe, so blocked writes do not stay around.
        let (reader, w) = s3lite_rt::io::pipe(16);

        readers.push(new_metacache_reader(Box::new(s3lite_rt::io::BlockOnRead(reader))));

        // Send request to each disk.
        let wopts = WalkDirOptions {
            limit: options.per_disk_limit,
            bucket: options.bucket.clone(),
            base_dir: options.path.clone(),
            recursive: options.recursive,
            report_not_found: options.report_not_found,
            filter_prefix: options.filter_prefix.clone(),
            forward_to: options.forward_to.clone(),
            ..Default::default()
        };
        tokio::spawn(walk_with_fallback(disk.clone(), ctx.clone(), wopts, fds.clone(), w));
    }
    readers
}

// walkWithFallback walks the disk into w, and the fallback disks when it fails with a storage error.
async fn walk_with_fallback(disk: Disk, ctx: Ctx, wopts: WalkDirOptions, fds: FallbackDisks, mut w: PipeWriter) {
    let mut werr: Option<Error> = match &disk {
        None => Some(anyhow::Error::new(StorageError::DiskNotFound)),
        Some(disk) => disk.walk_dir(&ctx, wopts.clone(), &mut w).await.err(),
    };

    // fallback only when set.
    while let Some(fd) = fallback(&fds, &werr) {
        // This fallback is only set when
        // askDisks is less than total
        // number of disks per set.
        werr = fd.walk_dir(&ctx, wopts.clone(), &mut w).await.err();
        if werr.is_none() {
            break;
        }
    }
    w.finish(werr.map(s3lite_errkit::Shared::into_io)).await;
}
