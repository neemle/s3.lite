use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;

/// A POST restore on its way to the pools: the object, what POST asked for, the version it resolved and the restore lock
/// R it holds for the restore.
pub(super) struct PostedRestore<'a> {
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) options: ObjectOptions,
    pub(super) target: &'a ObjectInfo,
    pub(super) version_id: &'a str,
    pub(super) owner: Arc<RestoreOwner>,
}

impl PostedRestore<'_> {
pub(super) fn version(&self) -> VersionRef<'_> {
        VersionRef { bucket: self.bucket, object: self.object, version_id: self.version_id }
    }

/// Updates the restore fields of the version on the pool, the way POST asks. It returns the new attempt, when this POST
    /// started one.
    pub(super) async fn register(&self, pools: &ErasureServerPools, ctx: &Ctx, pool_index: usize, date: &str) -> (ObjectInfo, Option<Error>, Option<RestoreAttempt>) {
        let expected = new_restore_attempt(self.target);
        let request = self.options.transition.restore_request.clone().unwrap();
        let request_days = request.days.to_string(); // the closure below must be Send (RestoreObjectRequest holds non-Sync select state)
        let (bucket, object, restore_expiry) = (self.bucket, self.object, self.options.transition.restore_expiry);
        let mut attempt: Option<RestoreAttempt> = None;
        let set = pools.server_pools[pool_index].get_hashed_set(self.object);
        let (object_info, error) = set.update_restore_status(ctx, self.version(), &mut |object_info: &ObjectInfo, metadata: &mut HashMap<String, String>, _: &HashMap<String, bool>| -> Result<()> {
            if !expected.targets(object_info) {
                // Not the version POST resolved, or no longer transitioned.
                return Err(InvalidObjectState { bucket: bucket.to_string(), object: decode_dir_object(object), ..Default::default() }.into());
            }
            attempt = None;
            metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), request_days.clone());
            metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), date.to_string());
            if !object_info.restore_ongoing && !msgp::time_is_wire_zero(&object_info.restore_expires) {
                // Cleanup removes a restored copy together with its header.
                metadata.insert(xhttp::AMZ_RESTORE.to_string(), completed_restore_obj(restore_expiry).string());
                metadata.remove(RESTORE_ATTEMPT_KEY);
                return Ok(());
            }
            let new_attempt = new_restore_attempt(object_info);
            metadata.insert(xhttp::AMZ_RESTORE.to_string(), ongoing_restore_obj().string());
            metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), new_attempt.id.clone());
            attempt = Some(new_attempt);
            Ok(())
        }).await;
        (object_info, error, attempt)
    }
}
