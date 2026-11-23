use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath,
    VersionLoc,
};
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint,
    FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions,
    StatInfo, StorageError, UpdateMetadataOpts, VolInfo,
};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};

/// The drive operations a rule can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    CheckParts,
    CheckPartsCorrupt,
    CreateFile,
    DeleteVersion,
    DiskInfo,
    ReadVersion,
    ReadXl,
    RenameData,
    RenameFile,
    UpdateMetadata,
    WriteMetadata,
}
