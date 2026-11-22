//! Items lowered out of `cmd/erasure_sets/part_04_impl_erasure_sets` so that the crates form a DAG (services split, phase A).

use s3lite_erasure::env::StorageOpts;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::cmd::DiskInfo;
use s3lite_ports::cmd::DrivePos;
use s3lite_types::domain::types::ErasureError;
use crate::cmd::ErasureSets;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_erasure::cmd::FormatErasureV3;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use s3lite_xl_storage::cmd::XlStorageDiskIDCheck;
use anyhow::anyhow;
use crate::cmd::calc_common_writes_deletes;
use s3lite_erasure::cmd::check_format_erasure_values;
use s3lite_erasure::cmd::close_storage_disks;
use s3lite_erasure::cmd::count_errs;
use crate::cmd::find_disk_index_by_disk_id;
use crate::cmd::formats_to_drives_info;
use s3lite_erasure::cmd::get_format_erasure_in_quorum;
use crate::cmd::healing_log_if;
use s3lite_erasure::cmd::init_storage_disks_with_errors;
use s3lite_erasure::cmd::load_format_erasure_all;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_erasure::cmd::new_heal_format_sets;
use s3lite_rpc_client::cmd::new_storage_rest_client;
use s3lite_erasure::cmd::save_format_erasure;
use crate::cmd::transition_object;
use s3lite_ctx::Ctx;
use s3lite_s3client::pkg::tags;
use s3lite_admin_types as admin_types;

// The healing of `format.json` of the drives that were replaced: each of them gets a new format, and is put in place.
pub struct FormatHealing<'sets> {
    pub erasure_sets: &'sets ErasureSets,
    pub ctx: &'sets Ctx,
    pub storage_disks: &'sets [Option<Arc<dyn StorageAPI>>],
    pub ref_format: FormatErasureV3,
    pub result: admin_types::HealResultItem,
}

impl FormatHealing<'_> {
    pub async fn heal(mut self, formats: &[Option<FormatErasureV3>], drive_errors: &[Option<Error>]) -> admin_types::HealResultItem {
        let erasure_sets = self.erasure_sets;
        let format_op_id = must_get_uuid();

        // Initialize a new set of set formats which will be written to disk.
        let (new_format_sets, current_disks_info) = new_heal_format_sets(&self.ref_format, erasure_sets.set_count, erasure_sets.set_drive_count, formats, drive_errors);
        let mut new_formats = self.new_formats_by_drive(&new_format_sets);
        self.save_formats(&mut new_formats, &format_op_id).await;

        // The new disks are built first (async), then swapped in under the lock (no awaits under lock).
        let _mu = erasure_sets.erasure_disks_mu.write();
        for (index, format) in new_formats.iter().enumerate() {
            if let Some(format) = format {
                self.install(index, format, &current_disks_info);
            }
        }
        self.result
    }

    // The new formats by drive position; the drives that get one are ok after the healing.
    pub fn new_formats_by_drive(&mut self, new_format_sets: &[Vec<Option<FormatErasureV3>>]) -> Vec<Option<FormatErasureV3>> {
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
    pub async fn save_formats(&self, new_formats: &mut [Option<FormatErasureV3>], format_op_id: &str) {
        for (disk, new_format) in self.storage_disks.iter().zip(new_formats.iter_mut()) {
            let (Some(disk), Some(format)) = (disk, new_format.as_ref()) else { continue };
            let Err(error) = save_format_erasure(disk, format, format_op_id, self.erasure_sets.deps.engine.as_ref()).await else { continue };
            healing_log_if(self.ctx, &anyhow!("Drive {} failed to write updated 'format.json': {}", disk.string(), error), &[]);
            let _ = disk.close(); // Go ignores the returned error
            *new_format = None; // this disk failed to write new format
        }
    }

    // Puts the drive that got a new format at its position, in place of the drive that held it.
    pub fn install(&self, index: usize, format: &FormatErasureV3, current_disks_info: &[Vec<DiskInfo>]) {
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

        let Some(mut disk) = self.storage_disks[index].clone() else { return };
        if disk.is_local() {
            self.track_deletes(&disk, &current_disks_info[set_index]);
        } else {
            let Some(client) = self.reconnect_remote(&disk) else { return };
            disk = client;
        }

        erasure_sets.erasure_disks.write()[set_index][drive_index] = Some(disk.clone());

        if disk.is_local() {
            let dist = erasure_sets.deps.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst);
            erasure_sets.deps.drives.register(DrivePos { pool: erasure_sets.pool_index, set: set_index, drive: drive_index }, &disk, dist);
        }
    }

    // A local drive carries the number of deletes the drives of its set agree on, and is monitored again.
    pub fn track_deletes(&self, disk: &Arc<dyn StorageAPI>, set_disks_info: &[DiskInfo]) {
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
    pub fn reconnect_remote(&self, disk: &Arc<dyn StorageAPI>) -> Option<Arc<dyn StorageAPI>> {
        let _ = disk.close(); // Go ignores the returned error
        let deps = &self.erasure_sets.deps;
        let client = new_storage_rest_client(disk.endpoint(), true, &deps.grid.load_full().expect("globalGrid not initialized"), deps.rpc.clone()).ok()?;
        Some(Arc::new(client))
    }
}

impl ErasureSets {
    // HealFormat - heals missing `format.json` on fresh unformatted disks.
    pub async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> (admin_types::HealResultItem, Option<Error>) {
        let (storage_disks, _) = init_storage_disks_with_errors(&self.endpoints.endpoints, StorageOpts {
            clean_up: false,
            health_check: false,
            ..Default::default()
        }, self.deps.engine.as_ref()).await;

        // Go: defer closeStorageDisks(storageDisks) when err != nil; emulate via inner fn.
        let (result, error) = self.heal_format_inner(ctx, dry_run, &storage_disks).await;
        if error.is_some() {
            close_storage_disks(&storage_disks);
        }
        (result, error)
    }

    pub async fn heal_format_inner(&self, ctx: &Ctx, dry_run: bool, storage_disks: &[Option<Arc<dyn StorageAPI>>]) -> (admin_types::HealResultItem, Option<Error>) {
        let (formats, drive_errors) = load_format_erasure_all(storage_disks, true, self.sys()).await;
        if let Err(error) = check_format_erasure_values(&formats, storage_disks, self.set_drive_count) {
            return (admin_types::HealResultItem::default(), Some(error));
        }

        let ref_format = match get_format_erasure_in_quorum(&formats) {
            Ok(format) => format,
            Err(error) => return (admin_types::HealResultItem::default(), Some(error)),
        };

        let result = self.format_heal_result(&formats, &drive_errors);

        if count_errs(&drive_errors, Some(&StorageError::UnformattedDisk)) == 0 {
            return (result, Some(ErasureError::NoHealRequired.into()));
        }

        // !reflect.DeepEqual(s.format, refFormat)
        if serde_json::to_value(&self.format).ok() != serde_json::to_value(&ref_format).ok() {
            // Format is corrupted and unrecognized by the running instance.
            healing_log_if(ctx, &anyhow!("Unable to heal the newly replaced drives due to format.json inconsistencies; please report this to s3.lite maintainers at the s3.lite issue tracker: {}",
                StorageError::CorruptedFormat), &[]);
            return (result, Some(StorageError::CorruptedFormat.into()));
        }

        if dry_run {
            return (result, None);
        }
        let healing = FormatHealing { erasure_sets: self, ctx, storage_disks, ref_format, result };
        (healing.heal(&formats, &drive_errors).await, None)
    }

    // Prepare heal-result: the state of the drives before the healing, which is also their state after it until healed.
    pub fn format_heal_result(&self, formats: &[Option<FormatErasureV3>], drive_errors: &[Option<Error>]) -> admin_types::HealResultItem {
        let before_drives = formats_to_drives_info(&self.endpoints.endpoints, formats, drive_errors);

        let mut result = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_METADATA,
            detail: "disk-format".to_string(),
            disk_count: self.set_count * self.set_drive_count,
            set_count: self.set_count as isize,
            ..Default::default()
        };
        result.before.drives = before_drives.clone();
        result.after.drives = before_drives;
        result
    }

    // HealObject - heals inconsistent object on a hashedSet based on object name.
    pub async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        let (res, error) = self.get_hashed_set(object.object).heal_object(ctx, object, version_id, options).await;
        error.map_or(Ok(res), Err)
    }

    // PutObjectMetadata - replace or add metadata to an existing object/version
    pub async fn put_object_metadata(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let er = self.get_hashed_set(object);
        er.put_object_metadata(bucket, object, options).await
    }

    // DecomTieredObject - moves tiered object to another pool during decommissioning.
    pub async fn decom_tiered_object(&self, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        let er = self.get_hashed_set(object.object);
        er.decom_tiered_object(object.bucket, object.object, file_info, options).await
    }

    // PutObjectTags - replace or add tags to an existing object
    pub async fn put_object_tags(&self, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let er = self.get_hashed_set(object.object);
        er.put_object_tags(object.bucket, object.object, tags, options).await
    }

    // DeleteObjectTags - delete object tags from an existing object
    pub async fn delete_object_tags(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let er = self.get_hashed_set(object);
        er.delete_object_tags(bucket, object, options).await
    }

    // GetObjectTags - get object tags from an existing object
    pub async fn get_object_tags(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<tags::Tags> {
        let er = self.get_hashed_set(object);
        er.get_object_tags(bucket, object, options).await
    }

    // TransitionObject - transition object content to target tier.
    pub async fn transition_object(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.get_hashed_set(object).transition_object(bucket, object, options).await
    }

    // CheckAbandonedParts - check object for abandoned parts.
    pub async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        self.get_hashed_set(object).check_abandoned_parts(ctx, bucket, object, &options).await
    }
}
