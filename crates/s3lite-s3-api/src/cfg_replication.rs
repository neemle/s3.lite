//! The bucket replication operations (Put, Get, Delete), step by step like the old handlers. A configuration needs a
//! versioned bucket and reachable destinations; with site replication on, only the root credential edits it. The
//! Legacy-only sub-resources (metrics, reset, check) are not part of the S3 surface.
use crate::access::Caller;
use crate::cfg_common::{api_error, from_stored_xml, require_bucket, to_xml};
use crate::ctx::Cx;
use crate::errors::from_api;
use s3lite_services::cmd::{
    BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE, NO_ERROR, validate_replication_destination,
    ValidateReplicationDestinationOptions,
};
use s3lite_services::internal::bucket::replication::{self, Config};
use s3lite_types::reloc::api_errors::{
    ERR_MALFORMED_XML, ERR_REPLICATION_DENY_EDIT_ERROR, ERR_REPLICATION_NEEDS_VERSIONING_ERROR,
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
    if !cx.state.buckets.bucket_versioning_sys.enabled(&bucket).await {
        return Err(cx.deny(ERR_REPLICATION_NEEDS_VERSIONING_ERROR));
    }
    let config = parsed(&req.input.replication_configuration)?;
    let opts = ValidateReplicationDestinationOptions {
        check_remote_bucket: true,
        ..Default::default()
    };
    let (same_target, api_err) = validate_replication_destination(cx.state, &cx.ctx, &bucket, &config, Some(&opts)).await;
    if api_err != *NO_ERROR {
        return Err(from_api(api_err));
    }
    config.ensure_valid(&bucket, same_target).map_err(|e| cx.fail(&e))?;
    let data = s3lite_xmlio::marshal(&config).map_err(|e| cx.fail(&e))?;
    cx.state
        .buckets
        .bucket_metadata_sys
        .update(&cx.ctx, &bucket, BUCKET_REPLICATION_CONFIG, data)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(PutBucketReplicationOutput::default()))
}

/// With site replication on, the configuration belongs to the site: only the root credential may change it.
fn check_editable(cx: &Cx, req: &S3Request<PutBucketReplicationInput>) -> S3Result<()> {
    if !cx.state.repl.site_replication_sys.is_enabled() {
        return Ok(());
    }
    let root = cx.state.iam.active_cred.read().access_key.clone();
    let caller = req
        .extensions
        .get::<Caller>()
        .map(|c| c.cred.access_key.clone())
        .unwrap_or_default();
    if caller == root {
        Ok(())
    } else {
        Err(cx.deny(ERR_REPLICATION_DENY_EDIT_ERROR))
    }
}

fn parsed(dto: &ReplicationConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto)?;
    replication::parse_config(&mut xml.as_slice()).map_err(|e| api_error(ERR_MALFORMED_XML, None, e.to_string()))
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
        .get_replication_config(&cx.ctx, &bucket)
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
    if cx.state.repl.site_replication_sys.is_enabled() {
        return Err(cx.deny(ERR_REPLICATION_DENY_EDIT_ERROR));
    }
    let sys = &cx.state.buckets.bucket_metadata_sys;
    sys.delete(&cx.ctx, &bucket, BUCKET_REPLICATION_CONFIG)
        .await
        .map_err(|e| cx.fail(&e))?;
    let targets = &cx.state.repl.bucket_target_sys;
    let listed = targets.list_bucket_targets(&cx.ctx, &bucket).map_err(|e| cx.fail(&e))?;
    for target in listed.targets.iter() {
        targets
            .remove_target(&cx.ctx, &bucket, &target.arn)
            .await
            .map_err(|e| cx.fail(&e))?;
    }
    sys.delete(&cx.ctx, &bucket, BUCKET_TARGETS_FILE)
        .await
        .map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(DeleteBucketReplicationOutput::default()))
}
