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
    request: S3Request<PutObjectLockConfigurationInput>,
) -> S3Result<S3Response<PutObjectLockConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("PutBucketObjectLockConfig", &request, &bucket, "")?;
    let dto = request
        .input
        .object_lock_configuration
        .as_ref()
        .ok_or_else(|| malformed("empty body"))?;
    let config = parsed(dto)?;
    if let Some(info) = logger::get_req_info(&context.ctx) {
        info.set_tags("retention", &config.to_string()); // audit log tags
    }
    let data = s3lite_xmlio::marshal(&config).map_err(|error| context.fail(&error))?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    // No configuration on a bucket that was not created with object lock.
    if let Err(error) = sys.get_object_lock_config(&bucket).await {
        let missing = s3lite_errkit::find::<_, BucketObjectLockConfigNotFound>(&error).is_some();
        return Err(if missing {
            context.deny(ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED)
        } else {
            context.fail(&error)
        });
    }
    let updated_at = sys
        .update(&context.ctx, &bucket, OBJECT_LOCK_CONFIG, data.clone())
        .await
        .map_err(|error| context.fail(&error))?;
    let metadata = new_sr_bucket_object_lock_meta(&bucket, Some(b64(&data)), updated_at);
    crate::cfg_common::site_hook(&context, metadata).await;
    Ok(S3Response::new(PutObjectLockConfigurationOutput::default()))
}

/// Enabled, with a default retention of days or years (not both) within the limits.
fn parsed(dto: &ObjectLockConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto)?;
    lock::parse_object_lock_config(&mut xml.as_slice()).map_err(|error| api_error(ERR_INVALID_ARGUMENT, None, error.to_string()))
}

pub(crate) async fn get_object_lock_configuration(
    request: S3Request<GetObjectLockConfigurationInput>,
) -> S3Result<S3Response<GetObjectLockConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketObjectLockConfig", &request, &bucket, "")?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    let (config, _) = sys.get_object_lock_config(&bucket).await.map_err(|error| context.fail(&error))?;
    let xml = s3lite_xmlio::marshal(&*config).map_err(|error| context.fail(&error))?;
    let dto: ObjectLockConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetObjectLockConfigurationOutput {
        object_lock_configuration: Some(dto),
    }))
}
