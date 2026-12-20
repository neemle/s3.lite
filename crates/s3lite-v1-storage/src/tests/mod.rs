//! The drive of the old crate and this one, side by side on directories of their own, asked the same.

/// The same call on both drives, the answers of the old one and of the new one.
macro_rules! both {
    ($pair:expr, $method:ident($($arg:expr),*)) => {{
        let old = $pair.old.$method(&$pair.ctx, $($arg.clone()),*).await;
        let new = $pair.new.$method(&$pair.ctx, $($arg.clone()),*).await;
        (old, new)
    }};
}

mod canceled;
mod entries;
mod errors;
mod forwarded;
mod parts;
mod pipe;
mod plain;
mod reads;
mod volumes;
mod writes;

use crate::V1Storage;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::{XlMetaSettings, new_endpoint};
use s3lite_v1_drive::{DriveSettings, Formats, V1Drive};
use s3lite_v1_layout::{NamingSettings, V1Layout};
use s3lite_v1_meta::drive_format;
use s3lite_v1_shards::V1Shards;
use s3lite_xl_storage::cmd::{XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::sync::Arc;

/// The host of the old drive: CI mode, so a temporary directory may sit on the root disk.
struct Host(DefaultXlStorageHost);

impl XlStorageHost for Host {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &s3lite_xl_storage::cmd::OsMetrics {
        self.0.os_metrics()
    }
}

fn old_storage(directory: &std::path::Path) -> Arc<XlStorageDiskIDCheck> {
    let endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    let host: Arc<dyn XlStorageHost> = Arc::new(Host(DefaultXlStorageHost::new()));
    let storage = new_xl_storage(endpoint, false, host, SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    new_xl_storage_disk_id_check(storage, false)
}

fn new_drive(directory: &std::path::Path) -> V1Drive {
    let layout = V1Layout::select(&NamingSettings { vendor: "", internal_prefix: None }, &[]).unwrap();
    let metadata = Arc::new(drive_format(XlMetaSettings { meta_prefix: MetaPrefix::default(), ..Default::default() }));
    let formats = Formats {
        layout: Arc::new(layout),
        metadata: metadata.clone(),
        shards: Arc::new(V1Shards),
        oldest: metadata,
    };
    let settings = DriveSettings { root: directory.to_path_buf(), position: None, writer_stamp: 0, global_sync: false };
    V1Drive::open(settings, formats).unwrap()
}

/// An old drive and a new one, each on a directory of its own that is removed with the pair.
pub(crate) struct Pair {
    _directories: [tempfile::TempDir; 2],
    pub(crate) old: Arc<XlStorageDiskIDCheck>,
    pub(crate) new: V1Storage,
    pub(crate) ctx: Ctx,
}

impl Pair {
    pub(crate) fn new() -> Self {
        let directories = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let old = old_storage(directories[0].path());
        let behind = old_storage(directories[1].path());
        let drive = Arc::new(new_drive(directories[1].path()));
        let new = V1Storage::new(drive, behind);
        Self { _directories: directories, old, new, ctx: Ctx::background() }
    }

    /// The path of a file below the directory of the new drive.
    pub(crate) fn new_path(&self, below: &str) -> std::path::PathBuf {
        self._directories[1].path().join(below)
    }
}

/// What an outcome tells without its value: whether it failed, and how.
pub(crate) fn told<T>(outcome: &anyhow::Result<T>) -> String {
    match outcome {
        Ok(_) => "ok".to_string(),
        // what comes before the first path in the text: the paths of the two drives are never the same
        Err(error) => format!("{error}").split('/').next().unwrap_or_default().to_string(),
    }
}

pub(crate) fn s(text: &str) -> String {
    text.to_string()
}

pub(crate) fn at(volume: &str, path: &str) -> StoragePath {
    StoragePath::new(volume, path)
}

/// Both drives hold a volume, the files below it, and a second volume.
pub(crate) async fn filled() -> Pair {
    let pair = Pair::new();
    for volume in ["bucket", "other"] {
        let (old, new) = both!(pair, make_vol(s(volume)));
        old.unwrap();
        new.unwrap();
    }
    for path in ["dir/a", "dir/b", "dir/sub/x", "top"] {
        let (old, new) = both!(pair, write_all(s("bucket"), s(path), b"data".to_vec()));
        old.unwrap();
        new.unwrap();
    }
    pair
}
