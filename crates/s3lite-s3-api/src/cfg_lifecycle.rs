//! The bucket lifecycle operations (Put, Get, Delete), step by step like the old handlers. The rules of the request are
//! validated against the object lock of the bucket and the transition tiers; a rule that loses its expiry stamps the
//! configuration so the scanner re-evaluates it.
use crate::cfg_common::{from_stored_xml, require_bucket, to_xml};
use crate::cfg_digest;
use crate::ctx::Cx;
use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, validate_transition_tier};
use s3lite_services::internal::bucket::lifecycle::{self, Lifecycle, Rule};
use s3lite_time::Timestamp;
use s3s::dto::{
    BucketLifecycleConfiguration, DeleteBucketLifecycleInput, DeleteBucketLifecycleOutput,
    GetBucketLifecycleConfigurationInput, GetBucketLifecycleConfigurationOutput, PutBucketLifecycleConfigurationInput,
    PutBucketLifecycleConfigurationOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;

/// The elements of the stored document that are ours (s3s' lifecycle documents do not know them).
const OURS: [&str; 4] = [
    "ExpiryUpdatedAt",
    "DelMarkerExpiration",
    "ExpiredObjectAllVersions",
    "AllVersionsExpiration",
];

pub(crate) async fn put_bucket_lifecycle_configuration(
    request: S3Request<PutBucketLifecycleConfigurationInput>,
) -> S3Result<S3Response<PutBucketLifecycleConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("PutBucketLifecycle", &request, &bucket, "")?;
    cfg_digest::require(&context, &request)?;
    let dto = request
        .input
        .lifecycle_configuration
        .as_ref()
        .ok_or_else(|| crate::cfg_common::malformed("empty body"))?;
    let mut lc = parsed(&context, &bucket, dto).await?;
    let removed = expiry_rule_removed(&context, &bucket, &lc).await?;
    if lc.has_expiry() || removed {
        lc.expiry_updated_at = Some(Timestamp::now());
    }
    let data = lc.marshal_xml_bytes().map_err(|error| context.fail(&error))?;
    context.state
        .buckets
        .bucket_metadata_sys
        .update(&context.ctx, &bucket, BUCKET_LIFECYCLE_CONFIG, data)
        .await
        .map_err(|error| context.fail(&error))?;
    Ok(S3Response::new(PutBucketLifecycleConfigurationOutput::default()))
}

/// The request rules, parsed and validated against the object lock of the bucket and the configured tiers.
async fn parsed(context: &Cx, bucket: &str, dto: &BucketLifecycleConfiguration) -> S3Result<Lifecycle> {
    let retention = context
        .state
        .buckets
        .bucket_object_lock_sys
        .get_value(bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let xml = to_xml(dto)?;
    let lc = lifecycle::parse_lifecycle_config_with_id(xml.as_slice()).map_err(|error| context.fail(&error))?;
    lc.ensure_valid(&retention).map_err(|error| context.fail(&error))?;
    validate_transition_tier(&context.state.tiers.tier_config_mgr, &lc)
        .await
        .map_err(|error| context.fail(&error))?;
    Ok(lc)
}

fn has_expiry(rule: &Rule) -> bool {
    !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null()
}

/// A rule of the stored configuration had an expiry and the new configuration drops the rule or its expiry.
async fn expiry_rule_removed(context: &Cx, bucket: &str, updated: &Lifecycle) -> S3Result<bool> {
    let metadata = context
        .state
        .buckets
        .bucket_metadata_sys
        .get_config_from_disk(&context.ctx, bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    if metadata.lifecycle_config_xml.is_empty() {
        return Ok(false);
    }
    let stored = Lifecycle::unmarshal_xml_bytes(&metadata.lifecycle_config_xml).map_err(|error| context.fail(&error))?;
    let new_rules: HashMap<&str, &Rule> = updated.rules.iter().map(|rule| (rule.id.as_str(), rule)).collect();
    let lost = |old: &Rule| has_expiry(old) && new_rules.get(old.id.as_str()).is_none_or(|new| !has_expiry(new));
    Ok(stored.rules.iter().any(lost))
}

pub(crate) async fn get_bucket_lifecycle_configuration(
    request: S3Request<GetBucketLifecycleConfigurationInput>,
) -> S3Result<S3Response<GetBucketLifecycleConfigurationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("GetBucketLifecycle", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    let (config, _) = context
        .state
        .buckets
        .bucket_metadata_sys
        .get_lifecycle_config(&bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let mut config = (*config).clone();
    config.expiry_updated_at = None; // internal bookkeeping, never part of the answer
    let xml = config.marshal_xml_bytes().map_err(|error| context.fail(&error))?;
    let dto: BucketLifecycleConfiguration = from_stored_xml(&xml, &OURS)?;
    Ok(S3Response::new(GetBucketLifecycleConfigurationOutput {
        rules: Some(dto.rules),
        ..Default::default()
    }))
}

pub(crate) async fn delete_bucket_lifecycle(
    request: S3Request<DeleteBucketLifecycleInput>,
) -> S3Result<S3Response<DeleteBucketLifecycleOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of("DeleteBucketLifecycle", &request, &bucket, "")?;
    require_bucket(&context, &bucket).await?;
    context.state
        .buckets
        .bucket_metadata_sys
        .delete(&context.ctx, &bucket, BUCKET_LIFECYCLE_CONFIG)
        .await
        .map_err(|error| context.fail(&error))?;
    Ok(S3Response::new(DeleteBucketLifecycleOutput::default()))
}
