use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntry};
use crate::prelude::Error;
use std::sync::Arc;
use futures::future::BoxFuture;
use s3lite_ports::ports::storage::StorageAPI;

//msgp:ignore listPathRawOptions
#[derive(Default)]
pub struct ListPathRawOptions {
    pub disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub fallback_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub bucket: String,
    pub path: String,
    pub recursive: bool,

    // Only return results with this prefix.
    pub filter_prefix: String,

    // Forward to this prefix before returning results.
    pub forward_to: String,

    // Minimum number of good disks to continue.
    // An error will be returned if this many disks returned an error.
    pub min_disks: i32,
    pub report_not_found: bool,

    // perDiskLimit will limit each disk to return n objects.
    // If <= 0 all results will be returned until canceled.
    pub per_disk_limit: i32,

    // Callbacks with results:
    // If set to nil, it will not be called.

    // agreed is called if all disks agreed.
    pub agreed: Option<Box<dyn FnMut(MetaCacheEntry) -> BoxFuture<'static, ()> + Send>>,

    // partial will be called when there is disagreement between disks.
    // if disk did not return any result, but also haven't errored
    // the entry will be empty and errs will
    // (the sync part runs inside the call, the returned future finishes sending)
    pub partial: Option<Box<dyn FnMut(&mut MetaCacheEntries, &[Option<Error>]) -> BoxFuture<'static, ()> + Send>>,

    // finished will be called when all streams have finished and
    // more than one disk returned an error.
    // Will not be called if everything operates as expected.
    pub finished: Option<Box<dyn FnMut(&[Option<Error>]) + Send>>,
}
