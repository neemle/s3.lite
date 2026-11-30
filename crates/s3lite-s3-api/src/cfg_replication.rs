//! The bucket replication operations (Put, Get, Delete), step by step like the old handlers. A configuration needs a
//! versioned bucket and reachable destinations; with site replication on, only the root credential edits it. The
//! Legacy-only sub-resources (metrics, reset, check) are not part of the S3 surface.
use crate::access::Caller;
use crate::cfg_common::{api_error, from_stored_xml, marshaled, to_xml};
use crate::ctx::Cx;
use crate::errors::from_api;
use s3lite_services::cmd::{
    BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE, NO_ERROR, validate_replication_destination,
    ValidateReplicationDestinationOptions,
};
use s3lite_services::internal::bucket::replication::{self, Config};
use s3lite_types::cmd::BucketRemoteTargetNotFound;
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
    request: S3Request<PutBucketReplicationInput>,
) -> S3Result<S3Response<PutBucketReplicationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.require_bucket(&bucket).await?;
    check_editable(&context, &request)?;
    if !context.state.buckets.bucket_versioning_sys.enabled(&bucket).await {
        return Err(context.deny(ERR_REPLICATION_NEEDS_VERSIONING_ERROR));
    }
    let config = parsed(&request.input.replication_configuration)?;
    let options = ValidateReplicationDestinationOptions {
        check_remote_bucket: true,
        ..Default::default()
    };
    let (same_target, api_err) = validate_replication_destination(context.state, &context.ctx, &bucket, &config, Some(&options)).await;
    if api_err != *NO_ERROR {
        return Err(from_api(api_err));
    }
    config.ensure_valid(&bucket, same_target).map_err(|error| context.fail(&error))?;
    let data = marshaled(&config);
    context.state
        .buckets
        .bucket_metadata_sys
        .update(&context.ctx, &bucket, BUCKET_REPLICATION_CONFIG, data)
        .await
        .map_err(|error| context.fail(&error))?;
    Ok(S3Response::new(PutBucketReplicationOutput::default()))
}

/// With site replication on, the configuration belongs to the site: only the root credential may change it.
fn check_editable(context: &Cx, request: &S3Request<PutBucketReplicationInput>) -> S3Result<()> {
    if !context.state.repl.site_replication_sys.is_enabled() {
        return Ok(());
    }
    let root = context.state.iam.active_cred.read().access_key.clone();
    let caller = request
        .extensions
        .get::<Caller>()
        .map(|credentials| credentials.cred.access_key.clone())
        .unwrap_or_default();
    if caller == root {
        Ok(())
    } else {
        Err(context.deny(ERR_REPLICATION_DENY_EDIT_ERROR))
    }
}

fn parsed(dto: &ReplicationConfiguration) -> S3Result<Config> {
    let xml = to_xml(dto);
    replication::parse_config(&mut xml.as_slice()).map_err(|error| api_error(ERR_MALFORMED_XML, None, error.to_string()))
}

pub(crate) async fn get_bucket_replication(
    request: S3Request<GetBucketReplicationInput>,
) -> S3Result<S3Response<GetBucketReplicationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.require_bucket(&bucket).await?;
    let (config, _) = context
        .state
        .buckets
        .bucket_metadata_sys
        .get_replication_config(&context.ctx, &bucket)
        .await
        .map_err(|error| context.fail(&error))?;
    let xml = marshaled(&*config);
    from_stored_xml(&xml, &OURS).map(|dto: ReplicationConfiguration| S3Response::new(GetBucketReplicationOutput {
        replication_configuration: Some(dto),
    }))
}

/// Removes the configuration and every remote target of the bucket.
pub(crate) async fn delete_bucket_replication(
    request: S3Request<DeleteBucketReplicationInput>,
) -> S3Result<S3Response<DeleteBucketReplicationOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.require_bucket(&bucket).await?;
    if context.state.repl.site_replication_sys.is_enabled() {
        return Err(context.deny(ERR_REPLICATION_DENY_EDIT_ERROR));
    }
    let sys = &context.state.buckets.bucket_metadata_sys;
    sys.delete(&context.ctx, &bucket, BUCKET_REPLICATION_CONFIG)
        .await
        .map_err(|error| context.fail(&error))?;
    let targets = &context.state.repl.bucket_target_sys;
    let listed = match targets.list_bucket_targets(&context.ctx, &bucket) {
        Ok(listed) => listed.targets,
        Err(error) if s3lite_errkit::find::<_, BucketRemoteTargetNotFound>(&error).is_some() => Vec::new(),
        Err(error) => return Err(context.fail(&error)),
    };
    for target in &listed {
        // A concurrent deletion can remove a target after we listed it.
        if let Err(error) = targets.remove_target(&context.ctx, &bucket, &target.arn).await
            && s3lite_errkit::find::<_, BucketRemoteTargetNotFound>(&error).is_none()
        {
            return Err(context.fail(&error));
        }
    }
    sys.delete(&context.ctx, &bucket, BUCKET_TARGETS_FILE)
        .await
        .map_err(|error| context.fail(&error))?;
    Ok(S3Response::new(DeleteBucketReplicationOutput::default()))
}

#[cfg(test)]
mod deletion_tests;
