//! The bucket replication operations (Put, Get, Delete), step by step like the old handlers. A configuration needs a
//! versioned bucket and reachable destinations; with site replication on, only the root credential edits it. The
//! Legacy-only sub-resources (metrics, reset, check) are not part of the S3 surface.
use crate::access::Caller;
use crate::cfg_common::{api_error, from_stored_xml, require_bucket, to_xml};
use crate::ctx::Cx;
use crate::errors::from_api;
use s3lite_services::cmd::{
    bucketReplicationConfig, bucketTargetsFile, noError, validateReplicationDestination,
    validateReplicationDestinationOptions,
};
use s3lite_services::internal::bucket::replication::{self, Config};
use s3lite_types::reloc::api_errors::{
    ErrMalformedXML, ErrReplicationDenyEditError, ErrReplicationNeedsVersioningError,
};
use s3s::dto::{
    DeleteBucketReplicationInput, DeleteBucketReplicationOutput, GetBucketReplicationInput, GetBucketReplicationOutput,
    PutBucketReplicationInput, PutBucketReplicationOutput, ReplicationConfiguration,
};
use s3s::{S3Request, S3Response, S3Result};

/// The elements of the stored document that s3s' replication documents do not know (none: the extension feature of s3s
/// carries `DeleteReplication`, the switch that replicates deletes of versions).
const OURS: [&str; 0] = [];

pub(crate) async fn put_bucket_replication(
    req: S3Request<PutBucketReplicationInput>,
) -> S3Result<S3Response<PutBucketReplicationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucketReplicationConfig", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    check_editable(&cx, &req)?;
    if !cx.state.buckets.bucket_versioning_sys.Enabled(&bucket).await {
        return Err(cx.deny(ErrReplicationNeedsVersioningError));
    }
    let config = parsed(&req.input.replication_configuration)?;
    let opts = validateReplicationDestinationOptions {
        CheckRemoteBucket: true,
        ..Default::default()
    };
    let (same_target, api_err) = validateReplicationDestination(cx.state, &cx.ctx, &bucket, &config, Some(&opts)).await;
    if api_err != *noError {
        return Err(from_api(api_err));
    }
    config.Validate(&bucket, same_target).map_err(|e| cx.fail(&e))?;
    let data = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    cx.state
        .buckets
        .bucket_metadata_sys
        .Update(&cx.ctx, &bucket, bucketReplicationConfig, data)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(PutBucketReplicationOutput::default()))
}

/// With site replication on, the configuration belongs to the site: only the root credential may change it.
fn check_editable(cx: &Cx, req: &S3Request<PutBucketReplicationInput>) -> S3Result<()> {
    if !cx.state.repl.site_replication_sys.isEnabled() {
        return Ok(());
    }
    let root = cx.state.iam.active_cred.read().AccessKey.clone();
    let caller = req
        .extensions
        .get::<Caller>()
        .map(|c| c.cred.AccessKey.clone())
        .unwrap_or_default();
    if caller == root {
        Ok(())
    } else {
        Err(cx.deny(ErrReplicationDenyEditError))
    }
}

fn parsed(dto: &ReplicationConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto)?;
    replication::ParseConfig(&mut xml.as_slice()).map_err(|e| api_error(ErrMalformedXML, None, e.to_string()))
}

pub(crate) async fn get_bucket_replication(
    req: S3Request<GetBucketReplicationInput>,
) -> S3Result<S3Response<GetBucketReplicationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("GetBucketReplicationConfig", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    let (config, _) = cx
        .state
        .buckets
        .bucket_metadata_sys
        .GetReplicationConfig(&cx.ctx, &bucket)
        .await
        .map_err(|e| cx.fail(&e))?;
    let xml = s3lite_xmlio::marshal(&*config).map_err(|e| cx.fail(&e))?;
    let dto: ReplicationConfiguration = from_stored_xml(&xml, &OURS)?;
    Ok(S3Response::new(GetBucketReplicationOutput {
        replication_configuration: Some(dto),
    }))
}

/// Removes the configuration and every remote target of the bucket.
pub(crate) async fn delete_bucket_replication(
    req: S3Request<DeleteBucketReplicationInput>,
) -> S3Result<S3Response<DeleteBucketReplicationOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucketReplicationConfig", &req, &bucket, "")?;
    require_bucket(&cx, &bucket).await?;
    if cx.state.repl.site_replication_sys.isEnabled() {
        return Err(cx.deny(ErrReplicationDenyEditError));
    }
    let sys = &cx.state.buckets.bucket_metadata_sys;
    sys.Delete(&cx.ctx, &bucket, bucketReplicationConfig)
        .await
        .map_err(|e| cx.fail(&e))?;
    let targets = &cx.state.repl.bucket_target_sys;
    let listed = targets.ListBucketTargets(&cx.ctx, &bucket).map_err(|e| cx.fail(&e))?;
    for target in listed.Targets.iter() {
        targets
            .RemoveTarget(&cx.ctx, &bucket, &target.Arn)
            .await
            .map_err(|e| cx.fail(&e))?;
    }
    sys.Delete(&cx.ctx, &bucket, bucketTargetsFile)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(DeleteBucketReplicationOutput::default()))
}
