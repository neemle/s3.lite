use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use crate::{admin_types, s3_client};
use crate::internal::{auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

/// Online and offline drive counters per endpoint, built from a drive report.
pub(super) struct DriveCounters {
    pub(super) online: admin_types::BackendDisks,
    pub(super) offline: admin_types::BackendDisks,
}

impl DriveCounters {
    pub(super) fn new(disks_info: &[admin_types::Disk]) -> Self {
        let mut counters = Self { online: admin_types::BackendDisks::default(), offline: admin_types::BackendDisks::default() };
        for disk in disks_info {
            counters.offline.entry(disk.endpoint.clone()).or_insert(0);
            counters.online.entry(disk.endpoint.clone()).or_insert(0);
        }
        counters
    }

    pub(super) fn record(&mut self, disk: &admin_types::Disk) {
        let is_usable = disk.state == admin_types::DRIVE_STATE_OK || disk.state == admin_types::DRIVE_STATE_UNFORMATTED;
        let counter = if is_usable { &mut self.online } else { &mut self.offline };
        *counter.get_mut(&disk.endpoint).unwrap() += 1;
    }

    /// The root disks count as offline.
    pub(super) fn reclassify_root_disks(&mut self, disks_info: &[admin_types::Disk]) {
        for disk in disks_info.iter().filter(|disk| disk.root_disk) {
            *self.offline.get_mut(&disk.endpoint).unwrap() += 1;
            *self.online.get_mut(&disk.endpoint).unwrap() -= 1;
        }
    }
}
