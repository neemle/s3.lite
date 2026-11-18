//! The bucket policy operations (Put, Get, Delete) and GetBucketPolicyStatus, step by step like the old handlers.
use crate::cfg_common::{api_error, require_bucket, site_hook};
use crate::ctx::Cx;
use http::HeaderValue;
use http::header::CONTENT_TYPE;
use s3lite_services::cmd::{
    BUCKET_POLICY_CONFIG, canonical_bucket_policy, get_condition_values, MAX_BUCKET_POLICY_SIZE, parse_bucket_policy_strict_bytes,
};
use s3lite_services::internal::auth;
use s3lite_services::admin_types::{SRBucketMeta, SR_BUCKET_META_TYPE_POLICY};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{
    ERR_MALFORMED_XML, ERR_MISSING_CONTENT_LENGTH, ERR_POLICY_INVALID_VERSION, ERR_POLICY_TOO_LARGE,
};
use s3s::dto::{
    DeleteBucketPolicyInput, DeleteBucketPolicyOutput, GetBucketPolicyInput, GetBucketPolicyOutput,
    GetBucketPolicyStatusInput, GetBucketPolicyStatusOutput, PolicyStatus, PutBucketPolicyInput, PutBucketPolicyOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn put_bucket_policy(
    request: S3Request<PutBucketPolicyInput>,
) -> S3Result<S3Response<PutBucketPolicyOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("PutBucketPolicy", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let data = checked_policy(&context, &bucket, &request.input.policy)?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    let (result, error) = sys
        .update_and_parse_metadata(&context.ctx, &bucket, BUCKET_POLICY_CONFIG, data, false, false, None)
        .await;
    if let Some(error) = error {
        return Err(context.fail(&error));
    }
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_POLICY.to_string(),
        bucket: bucket,
        policy: result.meta.policy_config_json.clone(),
        updated_at: result.updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(PutBucketPolicyOutput::default()))
}

/// The policy document as it is stored: within the size limit, strictly parsed for the bucket, with a version,
/// canonical.
fn checked_policy(context: &Cx, bucket: &str, document: &str) -> S3Result<Vec<u8>> {
    let size = i64::try_from(document.len()).unwrap_or(i64::MAX);
    if size <= 0 {
        return Err(context.deny(ERR_MISSING_CONTENT_LENGTH));
    }
    if size > MAX_BUCKET_POLICY_SIZE {
        return Err(context.deny(ERR_POLICY_TOO_LARGE));
    }
    let parsed = parse_bucket_policy_strict_bytes(document.as_bytes(), bucket)
        .map_err(|error| api_error(ERR_MALFORMED_XML, Some("MalformedPolicy"), error.to_string()))?;
    if parsed.version.is_empty() {
        return Err(context.deny(ERR_POLICY_INVALID_VERSION));
    }
    let canonical = canonical_bucket_policy(&parsed).map_err(|error| context.fail(&error))?;
    Ok(canonical.unwrap_or_default())
}

pub(crate) async fn delete_bucket_policy(
    request: S3Request<DeleteBucketPolicyInput>,
) -> S3Result<S3Response<DeleteBucketPolicyOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("DeleteBucketPolicy", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let sys = &context.state.buckets.bucket_metadata_sys;
    let updated_at = sys
        .delete(&context.ctx, &bucket, BUCKET_POLICY_CONFIG)
        .await
        .map_err(|error| context.fail(&error))?;
    let metadata = SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_POLICY.to_string(),
        bucket: bucket,
        updated_at: updated_at,
        ..Default::default()
    };
    site_hook(&context, metadata).await;
    Ok(S3Response::new(DeleteBucketPolicyOutput::default()))
}

pub(crate) async fn get_bucket_policy(
    request: S3Request<GetBucketPolicyInput>,
) -> S3Result<S3Response<GetBucketPolicyOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketPolicy", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let config = context
        .state
        .buckets
        .policy_sys
        .get_value(&bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let data = canonical_bucket_policy(&config)
        .map_err(|error| context.fail(&error))?
        .unwrap_or_default();
    let document = String::from_utf8(data).map_err(|error| context.fail(&anyhow::Error::new(error)))?;
    let mut response = S3Response::new(GetBucketPolicyOutput { policy: Some(document) });
    response.headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(response)
}

/// Public means that an anonymous caller may both list the bucket and put objects into it.
pub(crate) async fn get_bucket_policy_status(
    request: S3Request<GetBucketPolicyStatusInput>,
) -> S3Result<S3Response<GetBucketPolicyStatusOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketPolicyStatus", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let readable = anonymous_may(&context, &bucket, policy::LIST_BUCKET_ACTION).await;
    let writable = anonymous_may(&context, &bucket, policy::PUT_OBJECT_ACTION).await;
    let status = PolicyStatus {
        is_public: Some(readable && writable),
    };
    Ok(S3Response::new(GetBucketPolicyStatusOutput {
        policy_status: Some(status),
    }))
}

async fn anonymous_may(context: &Cx, bucket: &str, action: policy::Action) -> bool {
    let args = policy::BucketPolicyArgs {
        action: action,
        bucket_name: bucket.to_string(),
        condition_values: get_condition_values(&context.state.iam, &context.head, "", &auth::anonymous_credentials()),
        is_owner: false,
        ..Default::default()
    };
    context.state.buckets.policy_sys.is_allowed(args).await
}
