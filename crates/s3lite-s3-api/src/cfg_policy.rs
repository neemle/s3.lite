//! The bucket policy operations (Put, Get, Delete) and GetBucketPolicyStatus, step by step like the old handlers.
use crate::cfg_common::{api_error, require_bucket, site_hook};
use crate::ctx::Cx;
use http::HeaderValue;
use http::header::CONTENT_TYPE;
use s3lite_services::cmd::{
    bucketPolicyConfig, canonicalBucketPolicy, getConditionValues, maxBucketPolicySize, parseBucketPolicyStrictBytes,
};
use s3lite_services::internal::auth;
use s3lite_services::admin_types::{SRBucketMeta, SRBucketMetaTypePolicy};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{
    ErrMalformedXML, ErrMissingContentLength, ErrPolicyInvalidVersion, ErrPolicyTooLarge,
};
use s3s::dto::{
    DeleteBucketPolicyInput, DeleteBucketPolicyOutput, GetBucketPolicyInput, GetBucketPolicyOutput,
    GetBucketPolicyStatusInput, GetBucketPolicyStatusOutput, PolicyStatus, PutBucketPolicyInput, PutBucketPolicyOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_policy(
    req: S3Request<PutBucketPolicyInput>,
) -> S3Result<S3Response<PutBucketPolicyOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketPolicy", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let data = checked_policy(&cx, &bucket, &req.input.policy)?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    let (result, err) = sys
        .updateAndParseMetadata(&cx.ctx, &bucket, bucketPolicyConfig, data, false, false, None)
        .await;
    if let Some(err) = err {
        return Err(cx.fail(&err));
    }
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypePolicy.to_string(),
        Bucket: bucket,
        Policy: result.meta.PolicyConfigJSON.clone(),
        UpdatedAt: result.updatedAt,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(PutBucketPolicyOutput::default()))
}

/// The policy document as it is stored: within the size limit, strictly parsed for the bucket, with a version,
/// canonical.
fn checked_policy(cx: &Cx, bucket: &str, document: &str) -> S3Result<Vec<u8>> {
    let size = i64::try_from(document.len()).unwrap_or(i64::MAX);
    if size <= 0 {
        return Err(cx.deny(ErrMissingContentLength));
    }
    if size > maxBucketPolicySize {
        return Err(cx.deny(ErrPolicyTooLarge));
    }
    let parsed = parseBucketPolicyStrictBytes(document.as_bytes(), bucket)
        .map_err(|e| api_error(ErrMalformedXML, Some("MalformedPolicy"), e.to_string()))?;
    if parsed.Version.is_empty() {
        return Err(cx.deny(ErrPolicyInvalidVersion));
    }
    let canonical = canonicalBucketPolicy(&parsed).map_err(|e| cx.fail(&e))?;
    Ok(canonical.unwrap_or_default())
}

pub(crate) async fn delete_bucket_policy(
    req: S3Request<DeleteBucketPolicyInput>,
) -> S3Result<S3Response<DeleteBucketPolicyOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucketPolicy", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let sys = &cx.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .Delete(&cx.ctx, &bucket, bucketPolicyConfig)
        .await
        .map_err(|e| cx.fail(&e))?;
    let meta = SRBucketMeta {
        Type: SRBucketMetaTypePolicy.to_string(),
        Bucket: bucket,
        UpdatedAt: updated_at,
        ..Default::default()
    };
    site_hook(&cx, meta).await;
    Ok(S3Response::new(DeleteBucketPolicyOutput::default()))
}

pub(crate) async fn get_bucket_policy(
    req: S3Request<GetBucketPolicyInput>,
) -> S3Result<S3Response<GetBucketPolicyOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketPolicy", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let config = cx
        .state
        .buckets
        .policy_sys
        .Get(&bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let data = canonicalBucketPolicy(&config)
        .map_err(|e| cx.fail(&e))?
        .unwrap_or_default();
    let document = String::from_utf8(data).map_err(|e| cx.fail(&anyhow::Error::new(e)))?;
    let mut resp = S3Response::new(GetBucketPolicyOutput { policy: Some(document) });
    resp.headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(resp)
}

/// Public means that an anonymous caller may both list the bucket and put objects into it.
pub(crate) async fn get_bucket_policy_status(
    req: S3Request<GetBucketPolicyStatusInput>,
) -> S3Result<S3Response<GetBucketPolicyStatusOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketPolicyStatus", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let readable = anonymous_may(&cx, &bucket, policy::ListBucketAction).await;
    let writable = anonymous_may(&cx, &bucket, policy::PutObjectAction).await;
    let status = PolicyStatus {
        is_public: Some(readable && writable),
    };
    Ok(S3Response::new(GetBucketPolicyStatusOutput {
        policy_status: Some(status),
    }))
}

async fn anonymous_may(cx: &Cx, bucket: &str, action: policy::Action) -> bool {
    let args = policy::BucketPolicyArgs {
        Action: action,
        BucketName: bucket.to_string(),
        ConditionValues: getConditionValues(&cx.state.iam, &cx.shim, "", &auth::AnonymousCredentials()),
        IsOwner: false,
        ..Default::default()
    };
    cx.state.buckets.policy_sys.IsAllowed(args).await
}
