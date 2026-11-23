use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::formats_drives::formats_to_drives_info;
use crate::erasure_sets::format_healing::FormatHealing;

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

pub(super) async fn heal_format_inner(&self, ctx: &Ctx, dry_run: bool, storage_disks: &[Option<Arc<dyn StorageAPI>>]) -> (admin_types::HealResultItem, Option<Error>) {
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
    pub(super) fn format_heal_result(&self, formats: &[Option<FormatErasureV3>], drive_errors: &[Option<Error>]) -> admin_types::HealResultItem {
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
