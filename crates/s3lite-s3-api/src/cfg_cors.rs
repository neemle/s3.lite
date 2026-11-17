//! The bucket CORS configuration operations (Put, Get, Delete), step by step like the old handlers. Only these three
//! operations are here: answering preflights and adding the CORS headers from the stored rules is a layer of the front.
use crate::cfg_common::{api_error, b64, from_stored_xml, malformed, require_bucket, site_hook, to_xml};
use crate::cfg_digest;
use crate::ctx::Cx;
use s3lite_services::cmd::{ConfigError, SrDeps, maxBucketCorsSize, updateLocalBucketCORSMetadata};
use s3lite_services::internal::bucket::cors;
use s3lite_services::admin_types::{SRBucketMeta, SRBucketMetaTypeCorsConfig};
use s3lite_types::reloc::api_errors::{
    ErrEntityTooLarge, ErrMalformedXML, ErrMissingContentLength, ErrNoSuchCORSConfiguration,
};
use s3s::dto::{
    CORSConfiguration, DeleteBucketCorsInput, DeleteBucketCorsOutput, GetBucketCorsInput, GetBucketCorsOutput,
    PutBucketCorsInput, PutBucketCorsOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_cors(req: S3Request<PutBucketCorsInput>) -> S3Result<S3Response<PutBucketCorsOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketCors", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    check_length(&cx)?;
    cfg_digest::require(&cx, &req)?;
    let data = validated(&req.input.cors_configuration)?;
    let updated_at = updateLocalBucketCORSMetadata(SrDeps::of(cx.state), &cx.objects, &bucket, Some(data.clone()))
        .await
        .map_err(|e| cx.fail(&e))?;
    // The XML travels base64 encoded so the site replication payload has no encoding trouble.
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeCorsConfig.to_string(),
        Bucket: bucket,
        Cors: Some(b64(&data)),
        UpdatedAt: updated_at,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(PutBucketCorsOutput::default()))
}

/// A document is there and fits the limit.
fn check_length(cx: &Cx) -> S3Result<()> {
    match cx.head.content_length {
        n if n <= 0 => Err(cx.deny(ErrMissingContentLength)),
        n if n > maxBucketCorsSize => Err(cx.deny(ErrEntityTooLarge)),
        _ => Ok(()),
    }
}

/// The XML to store: well formed, and within the S3 constraints on the rules.
fn validated(dto: &CORSConfiguration) -> S3Result<Vec<u8>> {
    let xml = to_xml(dto)?;
    let config = cors::ParseBucketCorsConfig(xml.as_slice())
        .map_err(|_| malformed("The XML you provided was not well-formed"))?;
    config
        .Validate()
        .map_err(|e| api_error(ErrMalformedXML, None, e.to_string()))?;
    Ok(xml)
}

pub(crate) async fn get_bucket_cors(req: S3Request<GetBucketCorsInput>) -> S3Result<S3Response<GetBucketCorsOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketCors", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let (xml, _) = match cx.state.buckets.bucket_metadata_sys.GetCorsConfigXML(&bucket).await {
        Ok(found) => found,
        Err(e) if s3lite_errkit::has(&e, &ConfigError::NotFound) => return Err(cx.deny(ErrNoSuchCORSConfiguration)),
        Err(e) => return Err(cx.fail(&e)),
    };
    let dto: CORSConfiguration = from_stored_xml(&xml, &[])?;
    Ok(S3Response::new(GetBucketCorsOutput {
        cors_rules: Some(dto.cors_rules),
    }))
}

pub(crate) async fn delete_bucket_cors(
    req: S3Request<DeleteBucketCorsInput>,
) -> S3Result<S3Response<DeleteBucketCorsOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucketCors", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let updated_at = updateLocalBucketCORSMetadata(SrDeps::of(cx.state), &cx.objects, &bucket, None)
        .await
        .map_err(|e| cx.fail(&e))?;
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypeCorsConfig.to_string(),
        Bucket: bucket,
        Cors: None,
        UpdatedAt: updated_at,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(DeleteBucketCorsOutput::default()))
}
