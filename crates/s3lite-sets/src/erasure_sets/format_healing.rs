use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::disk_hash::find_disk_index_by_disk_id;

// The healing of `format.json` of the drives that were replaced: each of them gets a new format, and is put in place.
pub(super) struct FormatHealing<'sets> {
    pub(super) erasure_sets: &'sets ErasureSets,
    pub(super) ctx: &'sets Ctx,
    pub(super) storage_disks: &'sets [Option<Arc<dyn StorageAPI>>],
    pub(super) ref_format: FormatErasureV3,
    pub(super) result: admin_types::HealResultItem,
}

impl FormatHealing<'_> {
pub(super) async fn heal(mut self, formats: &[Option<FormatErasureV3>], drive_errors: &[Option<Error>]) -> admin_types::HealResultItem {
        let erasure_sets = self.erasure_sets;
        let format_op_id = must_get_uuid();

        // Initialize a new set of set formats which will be written to disk.
        let (new_format_sets, current_disks_info) = new_heal_format_sets(&self.ref_format, erasure_sets.set_count, erasure_sets.set_drive_count, formats, drive_errors);
        let new_formats = self.new_formats_by_drive(&new_format_sets);
        let saved = self.save_formats(&new_formats, &format_op_id).await;

        // The new disks are built first (async), then swapped in under the lock (no awaits under lock).
        let _mu = erasure_sets.erasure_disks_mu.write();
        for (disk, format) in saved {
            self.install(disk, format, &current_disks_info);
        }
        self.result
    }

// The new formats by drive position; the drives that get one are ok after the healing.
    fn new_formats_by_drive(&mut self, new_format_sets: &[Vec<Option<FormatErasureV3>>]) -> Vec<Option<FormatErasureV3>> {
        let mut new_formats = vec![None; self.erasure_sets.set_count * self.erasure_sets.set_drive_count];
        for (index, format) in new_format_sets.iter().flatten().enumerate() {
            let Some(format) = format else { continue };
            let drive = &mut self.result.after.drives[index];
            drive.uuid = format.erasure.this.clone();
            drive.state = admin_types::DRIVE_STATE_OK.to_string();
            new_formats[index] = Some(format.clone());
        }
        new_formats
    }

// Save new formats `format.json` on unformatted disks.
    async fn save_formats<'format>(&self, new_formats: &'format [Option<FormatErasureV3>], format_op_id: &str) -> Vec<(Arc<dyn StorageAPI>, &'format FormatErasureV3)> {
        let mut saved = Vec::new();
        for (disk, new_format) in self.storage_disks.iter().zip(new_formats) {
            let (Some(disk), Some(format)) = (disk, new_format.as_ref()) else { continue };
            match save_format_erasure(disk, format, format_op_id, self.erasure_sets.deps.engine.as_ref()).await {
                Ok(()) => saved.push((disk.clone(), format)),
                Err(error) => {
                    healing_log_if(self.ctx, &anyhow!("Drive {} failed to write updated 'format.json': {}", disk.string(), error), &[]);
                    let _ = disk.close(); // Go ignores the returned error
                }
            }
        }
        saved
    }

// Puts the drive that got a new format at its position, in place of the drive that held it.
    fn install(&self, mut disk: Arc<dyn StorageAPI>, format: &FormatErasureV3, current_disks_info: &[Vec<DiskInfo>]) {
        let erasure_sets = self.erasure_sets;
        let (set_index, drive_index) = match find_disk_index_by_disk_id(&self.ref_format, &format.erasure.this) {
            Ok((set_index, drive_index)) => (set_index as usize, drive_index as usize),
            Err(error) => {
                healing_log_if(self.ctx, &error, &[]);
                return;
            }
        };

        if let Some(existing) = &erasure_sets.erasure_disks.read()[set_index][drive_index] {
            let _ = existing.close(); // Go ignores the returned error
        }

        if disk.is_local() {
            self.track_deletes(&disk, &current_disks_info[set_index]);
        } else {
            let Some(client) = self.reconnect_remote(&disk) else { return };
            disk = client;
        }

        erasure_sets.erasure_disks.write()[set_index][drive_index] = Some(disk.clone());

        if disk.is_local() {
            let dist = erasure_sets.deps.node.is_dist_erasure();
            erasure_sets.deps.drives.register(DrivePos { pool: erasure_sets.pool_index, set: set_index, drive: drive_index }, &disk, dist);
        }
    }

// A local drive carries the number of deletes the drives of its set agree on, and is monitored again.
    fn track_deletes(&self, disk: &Arc<dyn StorageAPI>, set_disks_info: &[DiskInfo]) {
        // TODO(port): disk.(*xlStorageDiskIDCheck) type assertion
        let Some(xl_disk) = disk.clone().as_any_arc().and_then(|any_disk| any_disk.downcast::<XlStorageDiskIDCheck>().ok()) else { return };
        let (_, common_deletes) = calc_common_writes_deletes(set_disks_info, self.erasure_sets.set_drive_count.div_ceil(2) as i32);
        xl_disk.total_deletes.store(common_deletes, std::sync::atomic::Ordering::SeqCst);
        let _ = xl_disk.storage.set_delete_attribute(common_deletes); // Go ignores the returned error

        if *self.erasure_sets.deps.life.drive_monitoring {
            tokio::spawn(xl_disk.monitor_disk_writable());
        }
    }

// Close the remote storage client, re-initialize with healthchecks.
    fn reconnect_remote(&self, disk: &Arc<dyn StorageAPI>) -> Option<Arc<dyn StorageAPI>> {
        let _ = disk.close(); // Go ignores the returned error
        let deps = &self.erasure_sets.deps;
        let client = new_storage_rest_client(disk.endpoint(), true, &deps.grid.load_full().expect("globalGrid not initialized"), deps.rpc.clone()).ok()?;
        Some(Arc::new(client))
    }
}

#[cfg(test)]
#[path = "format_healing_tests.rs"]
mod tests;
