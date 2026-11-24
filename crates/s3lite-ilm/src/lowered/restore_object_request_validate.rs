//! Items lowered out of `cmd/bucket_lifecycle/part_04_impl_restore_object_request` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use crate::cmd::eval_action_from_lifecycle;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::{lifecycle, replication};
use s3lite_bucket_rules::internal::bucket::object::lock;
use crate::internal::http as xhttp;
use s3lite_types::reloc::ilm::parse_restore_obj_status;

/// `validate` asks the object layer (a port above `s3lite-types`) whether the output bucket exists, so it is an extension
/// of `RestoreObjectRequest`, which lives in `s3lite-types`.
#[async_trait::async_trait]
pub trait RestoreObjectRequestValidate {
    /// validate a RestoreObjectRequest as per AWS S3 spec https://docs.aws.amazon.com/AmazonS3/latest/API/API_RestoreObject.html
    async fn validate(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()>;
}

// restoredCopyExpires reports whether the restored copy of oi, as read now,
// expires by its own reason: lifecycle expires the restored copy of this
// version, its restore deadline is valid and has passed, its transition is
// complete and no restore is running. Another rule falling due is no reason.
pub async fn restored_copy_expires(ctx: &Ctx, lc: &lifecycle::Lifecycle, lock_retention: lock::Retention, replication_config: Option<&replication::Config>, oi: &ObjectInfo) -> bool {
    if !eval_action_from_lifecycle(ctx, lc.clone(), lock_retention, replication_config, oi.clone()).await.action.delete_restored() {
        return false;
    }
    let Ok(status) = parse_restore_obj_status(
        oi.user_defined
            .get(xhttp::AMZ_RESTORE)
            .map_or("", std::string::String::as_str),
    ) else {
        return false;
    };
    let (expiry, completed) = status.expiry();
    // (every condition is a plain test: they are put together without a branch for each)
    completed & !expiry.is_zero() & utc_now().is_after(expiry) & (oi.transitioned_object.status == lifecycle::TRANSITION_COMPLETE) & !oi.restore_ongoing
}
