//! What a test drive holds after a write replaced a tiered version of a name.
use super::TestDrive;
use anyhow::Result;
use s3lite_types::cmd::StorageError;

impl TestDrive {
    /// The xl.meta a drive is left with when a write replaced a tiered version of the name: the entry of the new
    /// version, and the free-version record of the remote copy the replaced version pointed at. The record is
    /// written by XlMetaV2::add_free_version, the very rule a real drive applies to a rename that replaces the
    /// null version of a bucket (s3lite-xl-storage/src/cmd/xl_storage/error_glob.rs:31), so the bytes on the drive
    /// are the bytes a real drive holds after such a write.
    pub(crate) fn record_freed_tier_version(&self, bucket: &str, object: &str) -> Result<()> {
        let held = {
            let records = self.versions.lock();
            records.get(&(bucket.to_string(), object.to_string())).cloned().unwrap_or_default()
        };
        let replaced = held.first().cloned().ok_or(StorageError::FileNotFound)?;
        let mut metadata = crate::XlMetaV2::default();
        for version in held {
            metadata.add_version(version)?;
        }
        let mut freed = replaced.clone();
        freed.set_tier_free_version_id(&crate::must_get_uuid());
        metadata.add_free_version(freed)?;
        // The write that replaced the tiered version carries no transition fields of its own.
        let mut replacing = replaced;
        replacing.transition_status.clear();
        replacing.transition_tier.clear();
        replacing.transitioned_obj_name.clear();
        replacing.transition_version_id.clear();
        metadata.add_version(replacing)?;
        self.files.lock().insert((bucket.to_string(), format!("{object}/xl.meta")), metadata.append_to(Vec::new())?);
        Ok(())
    }
}
