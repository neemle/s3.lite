use crate::prelude::Result;
use super::super::*;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts};
use s3lite_time::Timestamp;
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

type DrivePath = (String, String);

#[derive(Default)]
struct Contents {
    metadata: HashMap<DrivePath, FileInfo>,
    files: HashMap<DrivePath, Vec<u8>>,
    volume_times: HashMap<String, Timestamp>,
}

impl Contents {
    fn directory_entries(&self, directory: &StoragePath) -> Vec<String> {
        let prefix = if directory.path.is_empty() {
            String::new()
        } else {
            format!("{}/", directory.path.trim_end_matches('/'))
        };
        let files = self.files.keys().map(|path| (path, false));
        let metadata_directories = self.metadata.keys().map(|path| (path, true));
        let mut names = BTreeSet::new();
        for ((volume, path), is_dir) in files.chain(metadata_directories) {
            if volume != &directory.volume {
                continue;
            }
            if let Some(suffix) = path.strip_prefix(&prefix) {
                let name = match suffix.split_once('/') {
                    Some((name, _)) => format!("{name}/"),
                    None if is_dir => format!("{suffix}/"),
                    None => suffix.to_owned(),
                };
                names.insert(name);
            }
        }
        names.into_iter().collect()
    }
}

pub(crate) struct MemoryDrive {
    index: usize,
    pub(super) endpoint: Endpoint,
    pub(super) healing: bool,
    online: AtomicBool,
    contents: Mutex<Contents>,
    fault: Mutex<Option<DriveFault>>,
    shard_finish: Mutex<Option<ShardFinish>>,
}

#[derive(Clone)]
struct ShardFinish {
    first_close: Ctx,
    succeeds: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum DriveFault {
    ReadMetadata(StorageError),
    CancelMetadataRead,
    CancelDuringMetadataQuorum,
    WriteMetadata(StorageError),
    ListDirectory(StorageError),
    ListSubdirectory(StorageError),
    ReadPartMetadata(StorageError),
    RenamePart(StorageError),
    UploadRemovedBeforeRename,
    RenameObject(StorageError),
    RemovePreviousData(StorageError),
    OfflineAfterRename,
}

#[derive(Debug)]
struct CancelDuringTally(Ctx);

impl std::fmt::Display for CancelDuringTally {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A disconnect while the scan is tallying this drive's read error.
        self.0.cancel();
        std::fmt::Display::fmt(&StorageError::FileAccessDenied, out)
    }
}

impl std::error::Error for CancelDuringTally {}

impl MemoryDrive {
    pub(super) fn new(index: usize) -> Self {
        Self {
            index,
            endpoint: Endpoint { is_local: true, ..Default::default() },
            healing: false,
            online: AtomicBool::new(true),
            contents: Mutex::default(),
            fault: Mutex::default(),
            shard_finish: Mutex::default(),
        }
    }

    pub(crate) fn metadata(&self, volume: &str, path: &str) -> Option<FileInfo> {
        self.contents.lock().unwrap().metadata.get(&(volume.into(), path.into())).cloned()
    }

    /// The paths of the files this drive holds in a volume below a prefix.
    pub(crate) fn files_under(&self, volume: &str, prefix: &str) -> Vec<String> {
        let mut paths: Vec<String> = self
            .contents
            .lock()
            .unwrap()
            .files
            .keys()
            .filter(|(file_volume, path)| file_volume == volume && path.starts_with(prefix))
            .map(|(_, path)| path.clone())
            .collect();
        paths.sort();
        paths
    }

    pub(super) fn set_volume_time(&self, volume: String, created: Timestamp) {
        self.contents.lock().unwrap().volume_times.insert(volume, created);
    }

    pub(crate) fn set_fault(&self, fault: Option<DriveFault>) {
        *self.fault.lock().unwrap() = fault;
    }

    pub(crate) fn set_online(&self, online: bool) {
        self.online.store(online, Ordering::SeqCst);
    }

    pub(super) fn fail_with_shards_buffered(&self, first_close: &Ctx, succeeds: bool) {
        *self.shard_finish.lock().unwrap() = Some(ShardFinish { first_close: first_close.clone(), succeeds });
    }
}

// StorageAPI's async methods use boxed futures. Keep the test double on that interface.
macro_rules! storage_method {
    ($name:ident $(<$($borrow:lifetime),+>)? ($this:ident $(, $arg:ident: $type:ty)*) -> $out:ty $body:block) => {
        fn $name<'drive, 'ctx, $($($borrow,)+)? 'future>(
            &'drive self, _ctx: &'ctx Ctx, $($arg: $type),*
        ) -> Pin<Box<dyn Future<Output = $out> + Send + 'future>>
        where
            'drive: 'future,
            'ctx: 'future,
            $($($borrow: 'future,)+)?
            Self: 'future,
        {
            let $this = self;
            Box::pin(async move $body)
        }
    };
}

macro_rules! unsupported_storage_methods {
    ($($name:ident $(<$($borrow:lifetime),+>)? ($($arg:ident: $type:ty),*) -> $out:ty;)*) => {
        $(storage_method!($name $(<$($borrow),+>)? (_drive $(, $arg: $type)*) -> $out {
            panic!("multipart issued an unexpected storage call: {}", stringify!($name));
        });)*
    };
}

#[path = "memory_storage_tests.rs"]
mod memory_storage;
