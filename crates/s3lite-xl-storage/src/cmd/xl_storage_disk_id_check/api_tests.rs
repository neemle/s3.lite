//! The wrapper the server puts around its own drive: every call checks the disk ID, is counted and timed, and runs
//! under the deadline of the drive before the drive itself is asked. The drive below the wrapper is a real formatted
//! drive in a temporary directory; only the two engine hooks of the host (the directory walker and the namespace
//! scanner, which belong to the running server) answer as doubles.
use super::super::*;
use super::*;
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::cmd::{new_file_info, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions, ObjectPartInfo};
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND};
use s3lite_types::cmd::{DeleteOptions, RenameOptions, UpdateMetadataOpts};
use s3lite_types::reloc::erasure::{BitrotVerifier, SHA256, WalkDirOptions};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;

mod drive_identity_and_plain_files;
mod object_checks_and_removal;
mod listing_and_counted_calls;
mod rename_and_inline_reads;
mod raw_reads_and_metadata_updates;
mod refused_writes_and_staging;
mod sd_cards_bulk_delete_and_scanner;

mod api_fixtures;
use api_fixtures::*;
