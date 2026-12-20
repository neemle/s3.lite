use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_lifecycle::version_lock::authoritative_history;
use crate::erasure_server_pool_lifecycle::drive_metas::DriveMetas;
use s3lite_ports::ports::metadata::{MetadataFormat, VersionsFailure};
use s3lite_stored_model::{Journal, VersionEntry};
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::drive_format;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolLifecycle1 {
    // objectVersions returns the versions of object that the drives of the set
    // hold authoritatively, newest first, without free versions. It returns no
    // versions when the set does not hold the object, and an error when the
    // drives cannot tell its complete history.
    //
    // Expiry deletes by this history, so a revision of a version, its header
    // and its metadata (versionRevision), counts only when more than half of
    // the configured drives and the read quorum of its metadata hold it. A
    // version that some drive shows without such a revision, or too many
    // unreadable drives, could hide what an expiry must not delete. Free
    // versions are tier GC records and do not count.
    async fn object_versions(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<Vec<FileInfo>>;
}

impl ErasureObjectsErasureServerPoolLifecycle1 for ErasureObjects {
    // objectVersions returns the versions of object that the drives of the set
    // hold authoritatively, newest first, without free versions. It returns no
    // versions when the set does not hold the object, and an error when the
    // drives cannot tell its complete history.
    //
    // Expiry deletes by this history, so a revision of a version, its header
    // and its metadata (versionRevision), counts only when more than half of
    // the configured drives and the read quorum of its metadata hold it. A
    // version that some drive shows without such a revision, or too many
    // unreadable drives, could hide what an expiry must not delete. Free
    // versions are tier GC records and do not count.
    async fn object_versions(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<Vec<FileInfo>> {
        let disks = self.get_disks();
        let (raw_file_infos, errs) = read_all_raw_file_info(&disks, bucket, object, false).await;
        let drives = DriveMetas::collect(&raw_file_infos, &errs);
        let object_ref = ObjectRef::new(bucket, object);
        if let Some(refusal) = drives.refusal(disks.len(), object_ref) {
            return Err(refusal);
        }

        let majority = disks.len() / 2 + 1;
        let quorum = VersionQuorum { erasure: self, ctx, object: object_ref, drive_count: disks.len() };
        let merged = authoritative_history(ctx, &drives, majority, &|ver: &VersionEntry| quorum.entry_read_quorum(ver)).map_err(|err| to_object_err(err, &[bucket, object]))?;
        let Some(merged) = merged else { return Ok(Vec::new()) }; // not in this set
        let format = drive_format(XlMetaSettings::default());
        let listed = format.encode(&Journal { versions: merged, ..Default::default() }).map_err(anyhow::Error::from).and_then(|record| format.list_versions(&record, bucket, object, false).map_err(VersionsFailure::into_error));
        let all = listed.map_err(|err| to_object_err(err, &[bucket, object]))?;
        Ok(all.into_iter().filter(|file_info| !file_info.tier_free_version()).collect())
    }
}
