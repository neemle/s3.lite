use crate::prelude::*;
use crate::*;
use crate::erasure_server_pool_lifecycle::version_lock::shallow_version_i_ds;
use crate::erasure_server_pool_lifecycle::undecodable_history::UndecodableHistory;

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
    pub metas: Vec<Vec<XlMetaV2ShallowVersion>>,
    // The metadata version of each of metas.
    pub meta_versions: Vec<u8>,
    // The metadata version that the merged result is decoded with.
    pub meta_v: u8,
    // Drives that could not be read or decoded.
    pub unknown: usize,
    pub undecodable: bool,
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
        let mut xl_meta = XlMetaV2::default();
        if xl_meta.load_or_convert(raw.buf.as_deref().unwrap_or_default()).is_err() {
            self.unknown += 1;
            self.undecodable = true;
            return;
        }
        self.metas.push(xl_meta.versions.clone());
        self.meta_versions.push(xl_meta.meta_v);
        self.meta_v = xl_meta.meta_v;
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
