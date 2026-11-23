use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_migration::context_migration::{context_error, migration_version_key, tally_readings};
use crate::erasure_server_pool_migration::drive_reading::DriveReading;
use crate::erasure_server_pool_migration::drive_version_reader::DriveVersionReader;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolMigration1 {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    fn migration_read_quorum(&self, disk_count: usize) -> usize;
    // The drives of the set, and how many of them must be online.
    fn drives_to_check(&self, object: ObjectRef<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, usize)>;
    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    async fn count_absent_migration_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, versions: &[FileInfo]) -> Result<usize>;
}

impl ErasureObjectsErasureServerPoolMigration1 for ErasureObjects {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    fn migration_read_quorum(&self, disk_count: usize) -> usize {
        if self.set_drive_count == 0 || self.set_drive_count != disk_count || self.default_parity_count > self.set_drive_count / 2 {
            return disk_count;
        }
        self.default_r_quorum()
    }

    // The drives of the set, and how many of them must be online.
    fn drives_to_check(&self, object: ObjectRef<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, usize)> {
        let disks = self.get_disks();
        if disks.is_empty() {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]));
        }
        let read_quorum = self.migration_read_quorum(disks.len());
        Ok((disks, read_quorum))
    }

    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    async fn count_absent_migration_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, versions: &[FileInfo]) -> Result<usize> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        if versions.is_empty() {
            return Ok(0);
        }
        let mut absent: HashSet<String> = versions.iter().map(|version| migration_version_key(&version.version_id)).collect();
        let (disks, read_quorum) = self.drives_to_check(object)?;
        // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
        let readings = futures::future::join_all(disks.iter().map(|disk| async move {
            match disk {
                Some(disk) => DriveVersionReader { ctx, object, disk }.read().await,
                None => DriveReading::Offline,
            }
        })).await;
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        let offline_count = tally_readings(readings, &mut absent, object)?;
        if disks.len() - offline_count < read_quorum {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]));
        }
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        Ok(absent.len())
    }
}
