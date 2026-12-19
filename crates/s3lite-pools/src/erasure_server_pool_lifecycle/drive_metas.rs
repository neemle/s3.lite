use crate::prelude::*;
use crate::*;
use crate::erasure_server_pool_lifecycle::version_lock::shallow_version_i_ds;
use crate::erasure_server_pool_lifecycle::undecodable_history::UndecodableHistory;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Revision as StoredRevision, VersionEntry};
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::{container_of, drive_format};

// ILM decides on the versions of an object that one pool holds: the scanner
// and the drive heal read the drives of one set, decommission and rebalance
// walk one pool, and a GET or HEAD of a version reads the pool that holds it.
// IsLatest, NumVersions and SuccessorModTime count only these. An object can
// have versions in several pools: from two concurrent first writes, from
// overwrites that went to another pool, from data movement. The expiries
// these decisions run delete in every pool, so a version that is the latest
// in its own pool but not of the object had a newer version hidden under a
// delete marker or deleted with all versions, and a delete marker without
// noncurrent versions in its pool was removed over the versions of another
// pool. Deciding on fewer versions only delays the expiry of a noncurrent
// version: its successor in the pool is not older than the one of the object,
// and fewer newer versions count against NewerNoncurrentVersions.
//
// Before an expiry deletes in any pool, it is evaluated again with the
// versions of the object in all pools, as the scanner would evaluate it if
// one pool held them all. An expiry that no longer applies is not run, as the
// recheck of a set does it: the scanner queues it again once the rule
// applies to the object.

// DriveMetas holds the version lists of the drives of one set that answered, and how many drives did not.
#[derive(Default)]
pub struct DriveMetas {
    // The versions of each drive, in the order of its record.
    pub metas: Vec<Vec<VersionEntry>>,
    // The revision of each version of each of metas, as the quorum of a read tells the versions apart.
    pub revisions: Vec<Vec<StoredRevision>>,
    // Drives that could not be read or decoded.
    pub unknown: usize,
    pub undecodable: bool,
}

// The versions of the record of a drive, and their revisions: a document of the first form is the container it converts to. The
// revision of a version is the one of the entry as the merge of the history verifies it, so that both hash the same bytes.
fn loaded(buffer: &[u8]) -> Option<(Vec<VersionEntry>, Vec<StoredRevision>)> {
    let format = drive_format(XlMetaSettings::default());
    let record = container_of(buffer).ok()?;
    let journal = format.decode(&record).ok()?;
    let revisions = journal.versions.iter().map(|version| format.revision(version)).collect();
    Some((journal.versions, revisions))
}

impl DriveMetas {
pub(super) fn collect(raw_file_infos: &[RawFileInfo], errs: &[Option<Error>]) -> DriveMetas {
        let mut drives = DriveMetas::default();
        for (raw, err) in raw_file_infos.iter().zip(errs) {
            drives.add(raw, err.as_ref());
        }
        drives
    }

pub(super) fn add(&mut self, raw: &RawFileInfo, err: Option<&Error>) {
        if let Some(err) = err {
            if !s3lite_errkit::has(err, &StorageError::FileNotFound) && !s3lite_errkit::has(err, &StorageError::VolumeNotFound) {
                self.unknown += 1;
            }
            return;
        }
        let Some((versions, revisions)) = loaded(raw.buf.as_deref().unwrap_or_default()) else {
            self.unknown += 1;
            self.undecodable = true;
            return;
        };
        self.metas.push(versions);
        self.revisions.push(revisions);
    }

// Without an unknown drive the history is complete, also on one drive.
    pub(super) fn refusal(&self, drive_count: usize, object: ObjectRef<'_>) -> Option<Error> {
        if self.unknown == 0 || self.unknown < drive_count / 2 {
            return None;
        }
        let err = to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]);
        if self.undecodable {
            return Some(Error::new(UndecodableHistory { ids: shallow_version_i_ds(&self.metas), err }));
        }
        Some(err)
    }
}
