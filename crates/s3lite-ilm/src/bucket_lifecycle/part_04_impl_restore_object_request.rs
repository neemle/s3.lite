use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use anyhow::Error;
use s3lite_types::cmd::NotImplemented;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::ReqHead;
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use s3lite_service_core::cmd::RestoreObjectRequestValidate;
use anyhow::Result;
use s3lite_types::reloc::ilm::SELECT_RESTORE_REQUEST;
use s3lite_types::reloc::ilm::SelectParameters;
use anyhow::anyhow;
use s3lite_service_core::cmd::s3_log_if;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::http as xhttp;

pub use s3lite_types::reloc::ilm::{RestoreObjStatus, ongoing_restore_obj, completed_restore_obj, parse_restore_obj_status, is_restored_object_on_disk};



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



