use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
pub use s3lite_types::cmd::{RevisionKey, version_revision};

// VersionQuorum derives the read quorum of the metadata of a version of one object on the drives of a set.
pub struct VersionQuorum<'a> {
    pub erasure: &'a ErasureObjects,
    pub ctx: &'a Ctx,
    pub object: ObjectRef<'a>,
    pub drive_count: usize,
}

impl VersionQuorum<'_> {
    // versionReadQuorum returns the read quorum of the metadata of ver, as
    // objectQuorumFromMeta derives it when all drives of the set hold it, or
    // more than the drives when its metadata cannot be read. No drive has an error.
    pub fn read_quorum(&self, ver: &XlMetaV2ShallowVersion, meta_v: u8) -> usize {
        let unreadable = self.drive_count + 1;
        let mut version = XlMetaV2Version::default();
        if version.unmarshal_v(meta_v, &ver.meta).is_err() {
            return unreadable;
        }
        let Ok(file_info) = version.to_file_info(self.object.bucket, self.object.object, false) else {
            return unreadable;
        };
        let metas = vec![file_info; self.drive_count];
        let mut errs: Vec<Option<Error>> = (0..self.drive_count).map(|_| None).collect();
        match object_quorum_from_meta(self.ctx, &metas, &mut errs, self.erasure.default_parity_count as i64) {
            Ok((read_quorum, _)) => read_quorum as usize,
            Err(_) => unreadable,
        }
    }
}
