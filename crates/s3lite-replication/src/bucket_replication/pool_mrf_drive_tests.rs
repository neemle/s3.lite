//! The file of the failed replications that a node keeps on its own drives: what it writes there,
//! what it reads back, and what the backlog it reads heals at its targets.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events, planned};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::*;
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts, VolInfo};
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

mod mrf_drive_fixtures;
mod mrf_drive_storage;
mod mrf_drive_backlogs;
use mrf_drive_fixtures::{BUCKET, BacklogDrive, OBJECT, VERSION, backlog, backlog_file, entry, rule, version};
use mrf_drive_storage::{node, taken};
