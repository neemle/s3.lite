use crate::prelude::*;
use crate::*;
use crate::erasure_server_pool_delete_all::copies_delete::check_revision;
use crate::erasure_server_pool_delete_all::pool_drives::PoolDrives;
use crate::erasure_server_pool_delete_all::delete_all_writes::DeleteAllWrites;
use crate::erasure_server_pool_delete_all::delete_all_check::DeleteAllCheck;
use s3lite_ports::ports::metadata::{MetadataFormat, VersionsFailure};
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::drive_format;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolDeleteAll1 {
    // deleteAllDrives reads object on every drive of the set and checks each
    // revision of the versions ids that a drive holds with deleteAllRefuses, and
    // adds it to writes.
    // A minority of drives can hold a revision other than the accepted one, and
    // heal would later remove what the purge leaves on a drive, so a drive that
    // cannot be read or decoded refuses the key. A drive without the object
    // holds nothing to check. It returns the drive handles it read, which the
    // purge deletes on; a handle that a reconnect installs later is not used. A
    // handle names a drive, not a backend: a backend that replaces the drive
    // behind it starts empty and receives this object only from a write or a
    // heal of it, which take the object lock the purge holds.
    async fn delete_all_drives(&self, check: DeleteAllCheck<'_>, writes: &mut Option<DeleteAllWrites>) -> Result<PoolDrives>;
    // The purge remains refused. Heal each approved version explicitly,
    // including a noncurrent null version, before a later attempt retries.
    fn heal_approved_versions(&self, check: DeleteAllCheck<'_>);
    // Checks the revisions that one drive holds, from what reading its metadata returned.
    fn check_drive_history(&self, check: DeleteAllCheck<'_>, read: std::result::Result<&RawFileInfo, &Error>, writes: &mut Option<DeleteAllWrites>) -> Result<()>;
}

impl ErasureObjectsErasureServerPoolDeleteAll1 for ErasureObjects {
    // deleteAllDrives reads object on every drive of the set and checks each
    // revision of the versions ids that a drive holds with deleteAllRefuses, and
    // adds it to writes.
    // A minority of drives can hold a revision other than the accepted one, and
    // heal would later remove what the purge leaves on a drive, so a drive that
    // cannot be read or decoded refuses the key. A drive without the object
    // holds nothing to check. It returns the drive handles it read, which the
    // purge deletes on; a handle that a reconnect installs later is not used. A
    // handle names a drive, not a backend: a backend that replaces the drive
    // behind it starts empty and receives this object only from a write or a
    // heal of it, which take the object lock the purge holds.
    async fn delete_all_drives(&self, check: DeleteAllCheck<'_>, writes: &mut Option<DeleteAllWrites>) -> Result<PoolDrives> {
        let disks: PoolDrives = self.get_disks();
        let (raws, errs) = read_all_raw_file_info(&disks, check.object.bucket, check.object.object, false).await;
        if let Some(err) = context_error(check.ctx) {
            return Err(err);
        }
        for (raw, err) in raws.iter().zip(&errs) {
            self.check_drive_history(check, err.as_ref().map_or(Ok(raw), Err), writes)?;
        }
        Ok(disks)
    }

    // The purge remains refused. Heal each approved version explicitly,
    // including a noncurrent null version, before a later attempt retries.
    fn heal_approved_versions(&self, check: DeleteAllCheck<'_>) {
        for id in check.ids {
            self.add_partial(check.object.bucket, check.object.object, id);
        }
    }

    // Checks the revisions that one drive holds, from what reading its metadata returned.
    fn check_drive_history(&self, check: DeleteAllCheck<'_>, read: std::result::Result<&RawFileInfo, &Error>, writes: &mut Option<DeleteAllWrites>) -> Result<()> {
        let (bucket, object) = (check.object.bucket, check.object.object);
        let raw = match read {
            Ok(raw) => raw,
            Err(err) if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::VolumeNotFound) => return Ok(()),
            Err(_) => return Err(err_delete_all_history_unavailable()),
        };
        let format = drive_format(XlMetaSettings::default());
        let versions = match format.list_versions(raw.buf.as_deref().unwrap_or_default(), bucket, object, false) {
            Ok(versions) => versions,
            Err(VersionsFailure::Load(err)) => {
                if s3lite_errkit::has(&err, &StorageError::FileCorrupt) {
                    self.heal_approved_versions(check);
                }
                return Err(err_delete_all_history_unavailable());
            }
            Err(VersionsFailure::List(_)) => return Err(err_delete_all_history_unavailable()),
        };
        for file_info in &versions {
            check_revision(check, file_info, writes)?;
        }
        Ok(())
    }
}
