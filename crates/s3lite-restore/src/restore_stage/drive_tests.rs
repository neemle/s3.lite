use anyhow::Result;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint,
    FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError,
    UpdateMetadataOpts, VolInfo, XlMetaV2,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

// Keep the unused surface of the storage port explicit. An unexpected call fails the test.
macro_rules! unexpected_calls {
    ($(fn $name:ident($($parameter:ident: $kind:ty),*) -> $output:ty;)+) => {
        $(
            fn $name<'s, 'c, 'a>(&'s self, _ctx: &'c Ctx, $($parameter: $kind),*) -> BoxFuture<'a, $output>
            where
                's: 'a,
                'c: 'a,
                Self: 'a,
            {
                panic!("unexpected drive call: {}", stringify!($name));
            }
        )+
    };
}

#[derive(Default)]
pub(super) enum Rename {
    #[default]
    Publish,
    PublishThenReadOnly,
    Refuse,
    LoseAcknowledgment,
}

#[derive(Default)]
pub(super) enum Check {
    #[default]
    CheckFiles,
    LostPart,
    Disconnected,
}

pub(super) struct RestoreDrive {
    state: Mutex<DriveState>,
    rename: Rename,
    check: Check,
    replaced_directory: String,
}

struct DriveState {
    online: bool,
    metadata: FileInfo,
    reconnect: Option<(usize, FileInfo)>,
    read_only: bool,
    staged: HashMap<String, Vec<u8>>,
    removed: Vec<(String, String)>,
    renamed: Vec<String>,
}

impl RestoreDrive {
    pub(super) fn new(metadata: FileInfo, rename: Rename, check: Check, replaced_directory: &str) -> Self {
        Self {
            state: Mutex::new(DriveState {
                online: true,
                metadata,
                reconnect: None,
                read_only: false,
                staged: HashMap::new(),
                removed: Vec::new(),
                renamed: Vec::new(),
            }),
            rename,
            check,
            replaced_directory: replaced_directory.into(),
        }
    }

    pub(super) fn metadata(&self) -> FileInfo {
        self.state.lock().unwrap().metadata.clone()
    }

    pub(super) fn disconnect(&self) {
        self.state.lock().unwrap().online = false;
    }

    pub(super) fn reconnect_with(&self, file: FileInfo, missed_convergence_reads: usize) {
        let mut state = self.state.lock().unwrap();
        state.online = false;
        state.reconnect = Some((missed_convergence_reads, file));
    }

    pub(super) fn replace_metadata(&self, file: FileInfo) {
        self.state.lock().unwrap().metadata = file;
    }

    pub(super) fn removed(&self) -> Vec<(String, String)> {
        self.state.lock().unwrap().removed.clone()
    }

    pub(super) fn renamed(&self) -> Vec<String> {
        self.state.lock().unwrap().renamed.clone()
    }

    pub(super) fn staged_paths(&self) -> Vec<String> {
        let mut paths: Vec<_> = self.state.lock().unwrap().staged.keys().cloned().collect();
        paths.sort();
        paths
    }
}

mod restore_drive_storage_api;
