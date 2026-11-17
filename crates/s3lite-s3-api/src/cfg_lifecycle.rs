//! The bucket lifecycle operations (Put, Get, Delete), step by step like the old handlers. The rules of the request are
//! validated against the object lock of the bucket and the transition tiers; a rule that loses its expiry stamps the
//! configuration so the scanner re-evaluates it.
use crate::cfg_common::{from_stored_xml, require_bucket, to_xml};
use crate::cfg_digest;
use crate::ctx::Cx;
use s3lite_services::cmd::{bucketLifecycleConfig, validateTransitionTier};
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
    req: S3Request<PutBucketLifecycleConfigurationInput>,
) -> S3Result<S3Response<PutBucketLifecycleConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketLifecycle", &req, &bucket, "")?;
    cfg_digest::require(&cx, &req)?;
    let dto = req
        .input
        .lifecycle_configuration
        .as_ref()
        .ok_or_else(|| crate::cfg_common::malformed("empty body"))?;
    let mut lc = parsed(&cx, &bucket, dto).await?;
    let removed = expiry_rule_removed(&cx, &bucket, &lc).await?;
    if lc.HasExpiry() || removed {
        lc.ExpiryUpdatedAt = Some(Timestamp::now());
    }
    let data = lc.MarshalXMLBytes().map_err(|e| cx.fail(&e))?;
    cx.state
        .buckets
        .bucket_metadata_sys
        .Update(&cx.ctx, &bucket, bucketLifecycleConfig, data)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(PutBucketLifecycleConfigurationOutput::default()))
}

/// The request rules, parsed and validated against the object lock of the bucket and the configured tiers.
async fn parsed(cx: &Cx, bucket: &str, dto: &BucketLifecycleConfiguration) -> S3Result<Lifecycle> {
    let retention = cx
        .state
        .buckets
        .bucket_object_lock_sys
        .Get(bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let xml = to_xml(dto)?;
    let lc = lifecycle::ParseLifecycleConfigWithID(xml.as_slice()).map_err(|e| cx.fail(&e))?;
    lc.Validate(&retention).map_err(|e| cx.fail(&e))?;
    validateTransitionTier(&cx.state.tiers.tier_config_mgr, &lc)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(lc)
}

fn has_expiry(rule: &Rule) -> bool {
    !rule.Expiration.IsNull() || !rule.NoncurrentVersionExpiration.IsNull()
}

/// A rule of the stored configuration had an expiry and the new configuration drops the rule or its expiry.
async fn expiry_rule_removed(cx: &Cx, bucket: &str, updated: &Lifecycle) -> S3Result<bool> {
    let meta = cx
        .state
        .buckets
        .bucket_metadata_sys
        .GetConfigFromDisk(&cx.ctx, bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    if meta.LifecycleConfigXML.is_empty() {
        return Ok(false);
    }
    let stored = Lifecycle::UnmarshalXMLBytes(&meta.LifecycleConfigXML).map_err(|e| cx.fail(&e))?;
    let new_rules: HashMap<&str, &Rule> = updated.Rules.iter().map(|r| (r.ID.as_str(), r)).collect();
    let lost = |old: &Rule| has_expiry(old) && new_rules.get(old.ID.as_str()).is_none_or(|new| !has_expiry(new));
    Ok(stored.Rules.iter().any(lost))
}

pub(crate) async fn get_bucket_lifecycle_configuration(
    req: S3Request<GetBucketLifecycleConfigurationInput>,
) -> S3Result<S3Response<GetBucketLifecycleConfigurationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketLifecycle", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let (config, _) = cx
        .state
        .buckets
        .bucket_metadata_sys
        .GetLifecycleConfig(&bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let mut config = (*config).clone();
    config.ExpiryUpdatedAt = None; // internal bookkeeping, never part of the answer
    let xml = config.MarshalXMLBytes().map_err(|e| cx.fail(&e))?;
    let dto: BucketLifecycleConfiguration = from_stored_xml(&xml, &OURS)?;
    Ok(S3Response::new(GetBucketLifecycleConfigurationOutput {
        rules: Some(dto.rules),
        ..Default::default()
    }))
}

pub(crate) async fn delete_bucket_lifecycle(
    req: S3Request<DeleteBucketLifecycleInput>,
) -> S3Result<S3Response<DeleteBucketLifecycleOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucketLifecycle", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    cx.state
        .buckets
        .bucket_metadata_sys
        .Delete(&cx.ctx, &bucket, bucketLifecycleConfig)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(DeleteBucketLifecycleOutput::default()))
}
