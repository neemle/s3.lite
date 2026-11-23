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
use crate::drive_faults::op::Op;
use crate::drive_faults::rule::Rule;

/// The rules of a server, shared by all its drives.
#[derive(Default)]
pub struct DriveFaults {
    pub(super) rules: parking_lot::Mutex<Vec<Rule>>,
    pub(super) calls: parking_lot::Mutex<Vec<(usize, Op)>>,
}

impl DriveFaults {
pub fn inject(&self, rule: Rule) {
        self.rules.lock().push(rule);
    }

pub fn clear(&self) {
        self.rules.lock().clear();
    }

/// How many calls of `op` the drives of the server have seen.
    pub fn calls(&self, op: Op) -> usize {
        self.calls.lock().iter().filter(|(_, called)| *called == op).count()
    }

/// How many calls of `op` the drive has seen.
    pub fn calls_on(&self, drive: usize, op: Op) -> usize {
        self.calls.lock().iter().filter(|(called_drive, called)| *called_drive == drive && *called == op).count()
    }

/// The outcome of a call: none to let it through, otherwise the rule that fires.
    pub(super) fn fire(&self, drive: usize, op: Op) -> Option<Rule> {
        self.calls.lock().push((drive, op));
        let mut rules = self.rules.lock();
        let rule = rules.iter_mut().find(|rule| rule.op == op && rule.drive.is_none_or(|named| named == drive) && rule.count > 0)?;
        if rule.skip > 0 {
            rule.skip -= 1;
            return None;
        }
        rule.count = rule.count.saturating_sub(1);
        Some(rule.clone())
    }
}
