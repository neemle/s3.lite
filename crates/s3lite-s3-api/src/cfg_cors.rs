//! The bucket CORS configuration operations (Put, Get, Delete), step by step like the old handlers. Only these three
//! operations are here: answering preflights and adding the CORS headers from the stored rules is a layer of the front.
use crate::cfg_common::{api_error, b64, from_stored_xml, malformed, require_bucket, site_hook, to_xml};
use crate::cfg_digest;
use crate::ctx::Cx;
use s3lite_services::cmd::{ConfigError, SrDeps, MAX_BUCKET_CORS_SIZE, update_local_bucket_cors_metadata};
use s3lite_services::internal::bucket::cors;
use s3lite_services::admin_types::{SRBucketMeta, SR_BUCKET_META_TYPE_CORS_CONFIG};
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_MALFORMED_XML, ERR_MISSING_CONTENT_LENGTH, ERR_NO_SUCH_CORS_CONFIGURATION,
};
use s3s::dto::{
    CORSConfiguration, DeleteBucketCorsInput, DeleteBucketCorsOutput, GetBucketCorsInput, GetBucketCorsOutput,
    PutBucketCorsInput, PutBucketCorsOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_cors(request: S3Request<PutBucketCorsInput>) -> S3Result<S3Response<PutBucketCorsOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("PutBucketCors", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    check_length(&context)?;
    cfg_digest::require(&context, &request)?;
    let data = validated(&request.input.cors_configuration)?;
    let updated_at = update_local_bucket_cors_metadata(SrDeps::of(context.state), &context.objects, &bucket, Some(data.clone()))
        .await
        .map_err(|error| context.fail(&error))?;
    // The XML travels base64 encoded so the site replication payload has no encoding trouble.
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_CORS_CONFIG.to_string(),
        bucket: bucket,
        cors: Some(b64(&data)),
        updated_at: updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(PutBucketCorsOutput::default()))
}

/// A document is there and fits the limit.
fn check_length(context: &Cx) -> S3Result<()> {
    match context.head.content_length {
        n if n <= 0 => Err(context.deny(ERR_MISSING_CONTENT_LENGTH)),
        n if n > MAX_BUCKET_CORS_SIZE => Err(context.deny(ERR_ENTITY_TOO_LARGE)),
        _ => Ok(()),
    }
}

/// The XML to store: well formed, and within the S3 constraints on the rules.
fn validated(dto: &CORSConfiguration) -> S3Result<Vec<u8>> {
    let xml = to_xml(dto)?;
    let config = cors::parse_bucket_cors_config(xml.as_slice())
        .map_err(|_| malformed("The XML you provided was not well-formed"))?;
    config
        .ensure_valid()
        .map_err(|error| api_error(ERR_MALFORMED_XML, None, error.to_string()))?;
    Ok(xml)
}

pub(crate) async fn get_bucket_cors(request: S3Request<GetBucketCorsInput>) -> S3Result<S3Response<GetBucketCorsOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketCors", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let (xml, _) = match context.state.buckets.bucket_metadata_sys.get_cors_config_xml(&bucket).await {
        Ok(found) => found,
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return Err(context.deny(ERR_NO_SUCH_CORS_CONFIGURATION)),
        Err(error) => return Err(context.fail(&error)),
    };
    let dto: CORSConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetBucketCorsOutput {
        cors_rules: Some(dto.cors_rules),
    }))
}

pub(crate) async fn delete_bucket_cors(
    request: S3Request<DeleteBucketCorsInput>,
) -> S3Result<S3Response<DeleteBucketCorsOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("DeleteBucketCors", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let updated_at = update_local_bucket_cors_metadata(SrDeps::of(context.state), &context.objects, &bucket, None)
        .await
        .map_err(|error| context.fail(&error))?;
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_CORS_CONFIG.to_string(),
        bucket: bucket,
        cors: None,
        updated_at: updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(DeleteBucketCorsOutput::default()))
}
