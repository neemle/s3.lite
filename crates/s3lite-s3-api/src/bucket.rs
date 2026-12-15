//! Bucket operations: CreateBucket, HeadBucket and DeleteBucket (the namespace lifecycle with its site replication hooks and
//! notification events). ListBuckets lives in `bucket_list`, the bucket configuration in `bucket_cfg`.
use crate::convert::non_empty;
use crate::ctx::{event_params, Cx};
use crate::reply::Sink;
use s3lite_http::internal::http as xhttp;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, SrBucketDelete};
use s3lite_services::cmd::{
    authorize_request_with, EventArgs, GLOBAL_SRV_DEFAULT_REGION, extract_resp_elements, get_sr_bucket_delete_op, is_valid_location, repl_log_if,
    send_event_to, AuthCtx,
};
use s3lite_services::internal::{event, handlers};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::BucketNotEmpty;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_INVALID_REGION, ERR_NONE};
use s3s::dto::{
    BucketLocationConstraint, CreateBucketInput, CreateBucketOutput, DeleteBucketInput, DeleteBucketOutput,
    GetBucketLocationInput, GetBucketLocationOutput, HeadBucketInput, HeadBucketOutput,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};

/// The region a deployment without a configured one answers with.
const DEFAULT_REGION: &str = "us-east-1";

pub(crate) async fn create_bucket(request: S3Request<CreateBucketInput>) -> S3Result<S3Response<CreateBucketOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    let lock = request.input.object_lock_enabled_for_bucket.unwrap_or(false);
    check_location(&context, &request.input)?;
    if lock {
        require_lock_permissions(&context).await?;
    }
    let options = MakeBucketOptions { lock_enabled: lock, ..Default::default() };
    if let Err(error) = context.objects.make_bucket(&context.ctx, &bucket, options.clone()).await {
        // The site replication hook runs for a bucket that exists locally too, so every site gets it.
        if s3lite_errkit::find::<_, s3lite_types::cmd::BucketExists>(&error).is_some() {
            let _ = context.state.repl.site_replication_sys.make_bucket_hook(&bucket, options).await;
        }
        return Err(context.fail(&error));
    }
    context.state.notify.notification_sys.load_bucket_metadata(&GLOBAL_CONTEXT, &bucket).await;
    repl_log_if(&context.ctx, context.state.repl.site_replication_sys.make_bucket_hook(&bucket, options).await, &[]);
    announce(&context, &bucket, event::BUCKET_CREATED).await;
    Ok(S3Response::new(CreateBucketOutput { location: Some(format!("/{bucket}")), ..Default::default() }))
}

/// The location constraint must name the region of the deployment (empty means the default region).
fn check_location(context: &Cx, input: &CreateBucketInput) -> S3Result<()> {
    let wanted = input
        .create_bucket_configuration
        .as_ref()
        .and_then(|configuration| configuration.location_constraint.as_ref())
        .map(|location| location.as_str().to_string())
        .unwrap_or_default();
    let location = if wanted.is_empty() { context.host.site.snapshot().region() } else { wanted };
    if is_valid_location(context.state.host_ports(), &location) { Ok(()) } else { Err(context.deny(ERR_INVALID_REGION)) }
}

/// A bucket with object locking needs more permissions than a plain one: the lock configuration and the versioning it
/// switches on.
async fn require_lock_permissions(context: &Cx) -> S3Result<()> {
    let auth = AuthCtx::of(context.state);
    for action in [policy::PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION, policy::PUT_BUCKET_VERSIONING_ACTION] {
        if authorize_request_with(&auth, &context.ctx, &context.head, action).await != ERR_NONE {
            return Err(context.deny(ERR_ACCESS_DENIED));
        }
    }
    Ok(())
}

/// The bucket event with the request and response elements the notification targets show.
async fn announce(context: &Cx, bucket: &str, name: event::Name) {
    let mut sink = Sink::default();
    let w = &mut sink.headers;
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_ID, &context.info().request_id);
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_HOST_ID, context.host.node.local_node_name_hex());
    send_event_to(context.state, EventArgs {
        event_name: name,
        bucket_name: bucket.to_string(),
        req_params: event_params(context.state.host_ports(), &context.ctx, &context.head),
        resp_elements: extract_resp_elements(w),
        user_agent: context.head.value("User-Agent"),
        host: handlers::get_source_ip(&context.head.source()),
        ..Default::default()
    });
}

pub(crate) async fn head_bucket(request: S3Request<HeadBucketInput>) -> S3Result<S3Response<HeadBucketOutput>> {
    let context = Cx::of(&request);
    context.objects.get_bucket_info(&context.ctx, &request.input.bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let region = non_empty(&context.host.site.snapshot().region()).unwrap_or_else(|| DEFAULT_REGION.to_string());
    Ok(S3Response::new(HeadBucketOutput { bucket_region: Some(region), ..Default::default() }))
}

/// The region the bucket lives in; the default region answers with an empty constraint (the S3 convention for us-east-1).
pub(crate) async fn get_bucket_location(
    request: S3Request<GetBucketLocationInput>,
) -> S3Result<S3Response<GetBucketLocationOutput>> {
    let context = Cx::of(&request);
    context.objects.get_bucket_info(&context.ctx, &request.input.bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let region = context.host.site.snapshot().region();
    let location_constraint = (region != GLOBAL_SRV_DEFAULT_REGION).then(|| BucketLocationConstraint::from(region));
    Ok(S3Response::new(GetBucketLocationOutput { location_constraint }))
}

pub(crate) async fn delete_bucket(request: S3Request<DeleteBucketInput>) -> S3Result<S3Response<DeleteBucketOutput>> {
    let bucket = request.input.bucket.clone();
    let context = Cx::of(&request);
    context.objects.get_bucket_info(&context.ctx, &bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let options = delete_options(&context).await?;
    if let Err(error) = context.objects.delete_bucket(&context.ctx, &bucket, options).await {
        return Err(not_empty_hint(&context, &bucket, &error).await);
    }
    cleanup_metadata(&context, &bucket).await;
    announce(&context, &bucket, event::BUCKET_REMOVED).await;
    Ok(S3Response::new(DeleteBucketOutput::default()))
}

/// With site replication the delete is recorded for the peers, and needs the site group it belongs to.
async fn delete_options(context: &Cx) -> S3Result<DeleteBucketOptions> {
    let site = &context.state.repl.site_replication_sys;
    let enabled = site.is_enabled();
    let scope = if enabled { site.bucket_delete_scope().await.map_err(|error| context.fail(&error))? } else { String::new() };
    Ok(DeleteBucketOptions {
        sr_delete_op: get_sr_bucket_delete_op(enabled),
        sr_delete: (!scope.is_empty()).then(|| SrBucketDelete::local(scope)),
        ..Default::default()
    })
}

/// The error of a failed delete; a bucket that still holds versions says so (a client sees no object in a listing).
async fn not_empty_hint(context: &Cx, bucket: &str, error: &anyhow::Error) -> S3Error {
    let mut err = context.fail(error);
    let versions = &context.state.buckets.bucket_versioning_sys;
    if s3lite_errkit::find::<_, BucketNotEmpty>(error).is_some() && (versions.enabled(bucket).await || versions.suspended(bucket).await) {
        err.set_message("The bucket you tried to delete is not empty. You must delete all versions in the bucket.");
    }
    err
}

/// What outlives the bucket: its metadata on every node, the resync records of replication, the site replication hook.
async fn cleanup_metadata(context: &Cx, bucket: &str) {
    context.state.notify.notification_sys.delete_bucket_metadata(&context.ctx, bucket).await;
    if let Some(pool) = context.state.repl.replication_pool.get_value().await {
        pool.delete_resync_metadata(&context.ctx, bucket).await;
    }
    repl_log_if(&context.ctx, context.state.repl.site_replication_sys.delete_bucket_hook(bucket, false).await, &[]);
}

#[cfg(test)]
mod tests;
