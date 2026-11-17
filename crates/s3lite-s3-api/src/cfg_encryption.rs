//! The bucket encryption operations (Put, Get, Delete), step by step like the old handlers. A KMS key named by the
//! configuration must exist (a test key generation proves it); the config is stored as the XML we marshal.
use crate::cfg_common::{api_error, b64, from_stored_xml, require_bucket, site_hook, to_xml};
use crate::ctx::Cx;
use s3lite_services::cmd::{EncryptionError, bucketSSEConfig, validateBucketSSEConfig};
use s3lite_services::internal::bucket::encryption::BucketSSEConfig;
use s3lite_services::internal::kms;
use s3lite_services::admin_types::{SRBucketMeta, SRBucketMetaTypeSSEConfig};
use s3lite_types::reloc::api_errors::{ErrKMSNotConfigured, ErrMalformedXML, errorCodes};
use s3s::dto::{
    DeleteBucketEncryptionInput, DeleteBucketEncryptionOutput, GetBucketEncryptionInput, GetBucketEncryptionOutput,
    PutBucketEncryptionInput, PutBucketEncryptionOutput, ServerSideEncryptionConfiguration,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_encryption(
    req: S3Request<PutBucketEncryptionInput>,
) -> S3Result<S3Response<PutBucketEncryptionOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketEncryption", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let config = parsed(&req.input.server_side_encryption_configuration)?;
    check_kms(&cx, &config).await?;
    let data = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .Update(&cx.ctx, &bucket, bucketSSEConfig, data.clone())
        .await
        .map_err(|e| cx.fail(&e))?;
    // The XML travels base64 encoded so the site replication payload has no encoding trouble.
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeSSEConfig.to_string(),
        Bucket: bucket,
        SSEConfig: Some(b64(&data)),
        UpdatedAt: updated_at,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(PutBucketEncryptionOutput::default()))
}

/// One rule, an algorithm we support, a key id only with `aws:kms`.
fn parsed(dto: &ServerSideEncryptionConfiguration) -> S3Result<BucketSSEConfig> {
    let xml = to_xml(dto)?;
    validateBucketSSEConfig(&mut xml.as_slice()).map_err(|e| {
        let base = &errorCodes[&ErrMalformedXML];
        api_error(ErrMalformedXML, None, format!("{} ({})", base.Description, e))
    })
}

/// The KMS must be configured, and the key named by the rule must exist.
async fn check_kms(cx: &Cx, config: &BucketSSEConfig) -> S3Result<()> {
    let Some(kms) = cx.state.cfg.kms.as_ref() else {
        return Err(cx.deny(ErrKMSNotConfigured));
    };
    let key = config.KeyID();
    if key.is_empty() {
        return Ok(());
    }
    let context = kms::Context::from([("s3.lite admin API".to_string(), "ServerInfoHandler".to_string())]);
    let mut probe = kms::GenerateKeyRequest {
        Name: key,
        AssociatedData: context,
        ..Default::default()
    };
    match kms.GenerateKey(&mut probe).await {
        Ok(_) => Ok(()),
        Err(e) if s3lite_errkit::has(&e, &kms::ErrKeyNotFound) => {
            Err(cx.fail(&anyhow::Error::new(EncryptionError::KMSKeyNotFound)))
        }
        Err(e) => Err(cx.fail(&e)),
    }
}

pub(crate) async fn get_bucket_encryption(
    req: S3Request<GetBucketEncryptionInput>,
) -> S3Result<S3Response<GetBucketEncryptionOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketEncryption", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let (config, _) = cx
        .state
        .buckets
        .bucket_metadata_sys
        .GetSSEConfig(&bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let xml = s3lite_xmlio::marshal(&*config).map_err(|e| cx.fail(&e))?;
    let dto: ServerSideEncryptionConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetBucketEncryptionOutput {
        server_side_encryption_configuration: Some(dto),
    }))
}

pub(crate) async fn delete_bucket_encryption(
    req: S3Request<DeleteBucketEncryptionInput>,
) -> S3Result<S3Response<DeleteBucketEncryptionOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucketEncryption", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .Delete(&cx.ctx, &bucket, bucketSSEConfig)
        .await
        .map_err(|e| cx.fail(&e))?;
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeSSEConfig.to_string(),
        Bucket: bucket,
        SSEConfig: None,
        UpdatedAt: updated_at,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(DeleteBucketEncryptionOutput::default()))
}
