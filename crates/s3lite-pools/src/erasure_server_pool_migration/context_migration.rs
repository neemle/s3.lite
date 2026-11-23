use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_migration::drive_reading::DriveReading;
use crate::erasure_server_pool_migration::meta_cache_entry_callback::MetaCacheEntryCallback;

// Go ctx.Err(): the context here is a CancellationToken
pub(super) fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}

pub fn migration_version_key(version_id: &str) -> String {
    if version_id.is_empty() || version_id == NULL_VERSION_ID {
        return NULL_VERSION_ID.to_string();
    }
    version_id.to_string()
}

// Takes the versions that the drives hold out of the absent ones; returns how many drives are offline, or the failure
// of the first drive whose metadata cannot be trusted.
pub(super) fn tally_readings(readings: Vec<DriveReading>, absent: &mut HashSet<String>, object: ObjectRef<'_>) -> Result<usize> {
    let mut offline_count = 0;
    for reading in readings {
        match reading {
            DriveReading::Failed(err) => return Err(to_object_err(err, &[object.bucket, object.object])),
            DriveReading::Readable(stored) => remove_held_versions(absent, &stored),
            DriveReading::Offline => offline_count += 1,
        }
    }
    Ok(offline_count)
}

// The versions that a drive still holds are not absent.
fn remove_held_versions(absent: &mut HashSet<String>, stored: &[FileInfo]) {
    for version in stored {
        absent.remove(&migration_version_key(&version.version_id));
    }
}

// migrationObjectMetadata restores tags removed from the read representation.
// Keep the original revision, including ordered empty states, for the existing
// locked reconciliation at PUT or multipart completion. Moving is not a new
// tagging mutation, and the write must not modify the reader's metadata map.
pub fn migration_object_metadata(object_info: &ObjectInfo) -> HashMap<String, String> {
    let mut metadata = clone_mss(&object_info.user_defined);
    metadata.remove(xhttp::AMZ_OBJECT_TAGGING);
    if !object_info.user_tags.is_empty() {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), object_info.user_tags.clone());
    }
    metadata
}

// The options of the listing of a bucket (below a path) that hands the entries to the workers of a data movement.
// The callback blocks the lister until a worker ticket is available (Go: wk.Take() inside the callback), so the
// walk only ends after every entry it found has been taken by a worker.
pub fn data_movement_listing(disks: Vec<Option<Arc<dyn StorageAPI>>>, bucket: &str, path: &str, listing_quorum: i32, callback: MetaCacheEntryCallback) -> ListPathRawOptions {
    // How to resolve partial results.
    let mut resolver = MetadataResolutionParams {
        dir_quorum: listing_quorum, // make sure to capture all quorum ratios
        obj_quorum: listing_quorum, // make sure to capture all quorum ratios
        bucket: bucket.to_string(),
        ..Default::default()
    };
    let agreed_callback = callback.clone();
    ListPathRawOptions {
        disks,
        bucket: bucket.to_string(),
        path: path.to_string(),
        recursive: true,
        forward_to: String::new(),
        min_disks: listing_quorum,
        report_not_found: false,
        agreed: Some(Box::new(move |entry: MetaCacheEntry| agreed_callback(entry))),
        partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _: &[Option<Error>]| -> futures::future::BoxFuture<'static, ()> {
            match entries.resolve(&mut resolver) {
                (Some(entry), true) => callback(entry),
                _ => Box::pin(async {}),
            }
        })),
        finished: None,
        ..Default::default()
    }
}

// Whether the error says that the version is gone or was overwritten by a client.
pub fn is_gone_or_overwritten(err: &Error) -> bool {
    is_err_object_not_found(err) || is_err_version_not_found(err) || is_data_movement_over_write_err(err)
}
