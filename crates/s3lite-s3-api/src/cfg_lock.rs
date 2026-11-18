//! The object lock configuration operations (Put, Get), step by step like the old handlers: only a bucket that was
//! created with object lock accepts a configuration, and the configuration is stored as the XML we marshal.
use crate::cfg_common::{api_error, b64, from_stored_xml, malformed, to_xml};
use crate::ctx::Cx;
use s3lite_services::cmd::{new_sr_bucket_object_lock_meta, OBJECT_LOCK_CONFIG};
use s3lite_services::internal::bucket::object::lock::{self, Config};
use s3lite_services::internal::logger;
use s3lite_types::cmd::BucketObjectLockConfigNotFound;
use s3lite_types::reloc::api_errors::{ERR_INVALID_ARGUMENT, ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED};
use s3s::dto::{
    GetObjectLockConfigurationInput, GetObjectLockConfigurationOutput, ObjectLockConfiguration,
    PutObjectLockConfigurationInput, PutObjectLockConfigurationOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_object_lock_configuration(
    req: S3Request<PutObjectLockConfigurationInput>,
) -> S3Result<S3Response<PutObjectLockConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketObjectLockConfig", &req, &bucket, "")?;
    let dto = req
        .input
        .object_lock_configuration
        .as_ref()
        .ok_or_else(|| malformed("empty body"))?;
    let config = parsed(dto)?;
    if let Some(info) = logger::get_req_info(&cx.ctx) {
        info.set_tags("retention", &config.to_string()); // audit log tags
    }
    let data = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    // No configuration on a bucket that was not created with object lock.
    if let Err(err) = sys.get_object_lock_config(&bucket).await {
        let missing = s3lite_errkit::find::<_, BucketObjectLockConfigNotFound>(&err).is_some();
        return Err(if missing {
            cx.deny(ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED)
        } else {
            cx.fail(&err)
        });
    }
    let updated_at = sys
        .update(&cx.ctx, &bucket, OBJECT_LOCK_CONFIG, data.clone())
        .await
        .map_err(|e| cx.fail(&e))?;
    let meta = new_sr_bucket_object_lock_meta(&bucket, Some(b64(&data)), updated_at);
    crate::cfg_common::site_hook(&cx, meta).await;
    Ok(S3Response::new(PutObjectLockConfigurationOutput::default()))
}

/// Enabled, with a default retention of days or years (not both) within the limits.
fn parsed(dto: &ObjectLockConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto)?;
    lock::parse_object_lock_config(&mut xml.as_slice()).map_err(|e| api_error(ERR_INVALID_ARGUMENT, None, e.to_string()))
}

pub(crate) async fn get_object_lock_configuration(
    req: S3Request<GetObjectLockConfigurationInput>,
) -> S3Result<S3Response<GetObjectLockConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketObjectLockConfig", &req, &bucket, "")?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    let (config, _) = sys.get_object_lock_config(&bucket).await.map_err(|e| cx.fail(&e))?;
    let xml = s3lite_xmlio::marshal(&*config).map_err(|e| cx.fail(&e))?;
    let dto: ObjectLockConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetObjectLockConfigurationOutput {
        object_lock_configuration: Some(dto),
    }))
}
