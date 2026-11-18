//! The bucket encryption operations (Put, Get, Delete), step by step like the old handlers. A KMS key named by the
//! configuration must exist (a test key generation proves it); the config is stored as the XML we marshal.
use crate::cfg_common::{api_error, b64, from_stored_xml, require_bucket, site_hook, to_xml};
use crate::ctx::Cx;
use s3lite_services::cmd::{EncryptionError, BUCKET_SSE_CONFIG, validate_bucket_sse_config};
use s3lite_services::internal::bucket::encryption::BucketSSEConfig;
use s3lite_services::internal::kms;
use s3lite_services::admin_types::{SRBucketMeta, SR_BUCKET_META_TYPE_SSE_CONFIG};
use s3lite_types::reloc::api_errors::{ERR_KMS_NOT_CONFIGURED, ERR_MALFORMED_XML, ERROR_CODES};
use s3s::dto::{
    DeleteBucketEncryptionInput, DeleteBucketEncryptionOutput, GetBucketEncryptionInput, GetBucketEncryptionOutput,
    PutBucketEncryptionInput, PutBucketEncryptionOutput, ServerSideEncryptionConfiguration,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_encryption(
    request: S3Request<PutBucketEncryptionInput>,
) -> S3Result<S3Response<PutBucketEncryptionOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("PutBucketEncryption", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let config = parsed(&request.input.server_side_encryption_configuration)?;
    check_kms(&context, &config).await?;
    let data = s3lite_xmlio::marshal(&config).map_err(|error| context.fail(&error))?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .update(&context.ctx, &bucket, BUCKET_SSE_CONFIG, data.clone())
        .await
        .map_err(|error| context.fail(&error))?;
    // The XML travels base64 encoded so the site replication payload has no encoding trouble.
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_SSE_CONFIG.to_string(),
        bucket: bucket,
        sse_config: Some(b64(&data)),
        updated_at: updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(PutBucketEncryptionOutput::default()))
}

/// One rule, an algorithm we support, a key id only with `aws:kms`.
fn parsed(dto: &ServerSideEncryptionConfiguration) -> S3Result<BucketSSEConfig> {
    let xml = to_xml(dto)?;
    validate_bucket_sse_config(&mut xml.as_slice()).map_err(|error| {
        let base = &ERROR_CODES[&ERR_MALFORMED_XML];
        api_error(ERR_MALFORMED_XML, None, format!("{} ({})", base.description, error))
    })
}

/// The KMS must be configured, and the key named by the rule must exist.
async fn check_kms(cx: &Cx, config: &BucketSSEConfig) -> S3Result<()> {
    let Some(kms) = cx.state.cfg.kms.as_ref() else {
        return Err(cx.deny(ERR_KMS_NOT_CONFIGURED));
    };
    let key = config.key_id();
    if key.is_empty() {
        return Ok(());
    }
    let context = kms::Context::from([("s3.lite admin API".to_string(), "ServerInfoHandler".to_string())]);
    let mut probe = kms::GenerateKeyRequest {
        name: key,
        associated_data: context,
        ..Default::default()
    };
    match kms.generate_key(&mut probe).await {
        Ok(_) => Ok(()),
        Err(error) if s3lite_errkit::has(&error, &kms::ERR_KEY_NOT_FOUND) => {
            Err(cx.fail(&anyhow::Error::new(EncryptionError::KMSKeyNotFound)))
        }
        Err(error) => Err(cx.fail(&error)),
    }
}

pub(crate) async fn get_bucket_encryption(
    request: S3Request<GetBucketEncryptionInput>,
) -> S3Result<S3Response<GetBucketEncryptionOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketEncryption", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let (config, _) = context
        .state
        .buckets
        .bucket_metadata_sys
        .get_sse_config(&bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let xml = s3lite_xmlio::marshal(&*config).map_err(|error| context.fail(&error))?;
    let dto: ServerSideEncryptionConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetBucketEncryptionOutput {
        server_side_encryption_configuration: Some(dto),
    }))
}

pub(crate) async fn delete_bucket_encryption(
    request: S3Request<DeleteBucketEncryptionInput>,
) -> S3Result<S3Response<DeleteBucketEncryptionOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("DeleteBucketEncryption", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .delete(&context.ctx, &bucket, BUCKET_SSE_CONFIG)
        .await
        .map_err(|error| context.fail(&error))?;
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_SSE_CONFIG.to_string(),
        bucket: bucket,
        sse_config: None,
        updated_at: updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(DeleteBucketEncryptionOutput::default()))
}
