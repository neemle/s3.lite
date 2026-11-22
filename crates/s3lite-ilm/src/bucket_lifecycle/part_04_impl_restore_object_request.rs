use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::NotImplemented;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::ReqHead;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use s3lite_service_core::cmd::Result;
use s3lite_types::reloc::ilm::SELECT_RESTORE_REQUEST;
use s3lite_types::reloc::ilm::SelectParameters;
use anyhow::anyhow;
use s3lite_service_core::cmd::eval_action_from_lifecycle;
use s3lite_service_core::cmd::s3_log_if;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::http as xhttp;

pub use s3lite_types::reloc::ilm::{RestoreObjStatus, ongoing_restore_obj, completed_restore_obj, parse_restore_obj_status, is_restored_object_on_disk};

/// `validate` asks the object layer (a port above `s3lite-types`) whether the output bucket exists, so it is an extension
/// of `RestoreObjectRequest`, which lives in `s3lite-types`.
#[async_trait::async_trait]
pub trait RestoreObjectRequestValidate {
    /// validate a RestoreObjectRequest as per AWS S3 spec https://docs.aws.amazon.com/AmazonS3/latest/API/API_RestoreObject.html
    async fn validate(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()>;
}

#[async_trait::async_trait]
impl RestoreObjectRequestValidate for RestoreObjectRequest {
    async fn validate(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        if self.type_ != SELECT_RESTORE_REQUEST && !SelectParameters::is_blank(&self.select_parameters) {
            return Err(anyhow!("Select parameters can only be specified with SELECT request type"));
        }
        if self.type_ == SELECT_RESTORE_REQUEST && SelectParameters::is_blank(&self.select_parameters) {
            return Err(anyhow!("SELECT restore request requires select parameters to be specified"));
        }

        if self.type_ != SELECT_RESTORE_REQUEST && !self.output_location.is_blank() {
            return Err(anyhow!("OutputLocation required only for SELECT request type"));
        }
        if self.type_ == SELECT_RESTORE_REQUEST && self.output_location.is_blank() {
            return Err(anyhow!("OutputLocation required for SELECT requests"));
        }

        if self.days != 0 && self.type_ == SELECT_RESTORE_REQUEST {
            return Err(anyhow!("Days cannot be specified with SELECT restore request"));
        }
        if self.days == 0 && self.type_ != SELECT_RESTORE_REQUEST {
            return Err(anyhow!("restoration days should be at least 1"));
        }
        // Check if bucket exists.
        if !self.output_location.is_blank() {
            obj_api.get_bucket_info(ctx, &self.output_location.s3.bucket_name, BucketOptions::default()).await?;
            if self.output_location.s3.prefix.is_empty() {
                return Err(anyhow!("Prefix is a required parameter in OutputLocation"));
            }
            if self.output_location.s3.encryption.encryption_type != xhttp::AMZ_ENCRYPTION_AES {
                return Err(anyhow::Error::new(NotImplemented::default()));
            }
        }
        Ok(())
    }
}

// postRestoreOpts returns ObjectOptions with version-id from the POST restore object request for a given bucket and object.
pub async fn post_restore_opts(buckets: &BucketsState, ctx: &Ctx, request_head: &ReqHead, bucket: &str, object: &str) -> Result<ObjectOptions> {
    let versioned = buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await;
    let version_suspended = buckets.bucket_versioning_sys.prefix_suspended(bucket, object).await;
    let vid = request_head.form().get_value(xhttp::VERSION_ID).trim().to_string();
    if !vid.is_empty() && vid != NULL_VERSION_ID {
        if let Err(err) = uuid::Uuid::parse_str(&vid) {
            s3_log_if(ctx, Err::<(), Error>(anyhow!("{err}")), &[]);
            return Err(anyhow::Error::new(InvalidVersionID {
                bucket: bucket.to_string(),
                object: object.to_string(),
                version_id: vid.clone(), ..Default::default()
            }));
        }
        if !versioned && !version_suspended {
            return Err(anyhow::Error::new(InvalidArgument {
                bucket: bucket.to_string(),
                object: object.to_string(),
                err: Some(anyhow!("version-id specified {vid} but versioning is not enabled on {bucket}").into()), ..Default::default()
            }));
        }
    }
    Ok(ObjectOptions {
        versioned: versioned,
        version_suspended: version_suspended,
        version_id: vid,
        ..Default::default()
    })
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
    completed && !expiry.is_zero() && utc_now().is_after(expiry) &&
        oi.transitioned_object.status == lifecycle::TRANSITION_COMPLETE && !oi.restore_ongoing
}

