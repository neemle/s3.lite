//! Bucket operations: CreateBucket, HeadBucket and DeleteBucket (the namespace lifecycle with its site replication hooks and
//! notification events). ListBuckets lives in `bucket_list`, the bucket configuration in `bucket_cfg`.
use crate::convert::non_empty;
use crate::ctx::{event_params, Cx};
use crate::reply::Sink;
use s3lite_http::internal::http as xhttp;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions};
use s3lite_services::cmd::{
    authorize_request_with, EventArgs, GLOBAL_SRV_DEFAULT_REGION, extract_resp_elements, get_sr_bucket_delete_op, is_valid_location, repl_log_if,
    send_event_to, AuthCtx,
};
use s3lite_services::internal::{event, handlers, logger};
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

pub(crate) async fn create_bucket(req: S3Request<CreateBucketInput>) -> S3Result<S3Response<CreateBucketOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucket", &req, &bucket, "")?;
    let lock = req.input.object_lock_enabled_for_bucket.unwrap_or(false);
    check_location(&cx, &req.input)?;
    if lock {
        require_lock_permissions(&cx).await?;
    }
    let opts = MakeBucketOptions { lock_enabled: lock, ..Default::default() };
    if let Err(e) = cx.objects.make_bucket(&cx.ctx, &bucket, opts.clone()).await {
        // The site replication hook runs for a bucket that exists locally too, so every site gets it.
        if s3lite_errkit::find::<_, s3lite_types::cmd::BucketExists>(&e).is_some() {
            let _ = cx.state.repl.site_replication_sys.make_bucket_hook(&bucket, opts).await;
        }
        return Err(cx.fail(&e));
    }
    cx.state.notify.notification_sys.load_bucket_metadata(&GLOBAL_CONTEXT, &bucket).await;
    repl_log_if(&cx.ctx, cx.state.repl.site_replication_sys.make_bucket_hook(&bucket, opts).await, &[]);
    announce(&cx, &bucket, event::BUCKET_CREATED).await;
    Ok(S3Response::new(CreateBucketOutput { location: Some(format!("/{bucket}")), ..Default::default() }))
}

/// The location constraint must name the region of the deployment (empty means the default region).
fn check_location(cx: &Cx, input: &CreateBucketInput) -> S3Result<()> {
    let wanted = input
        .create_bucket_configuration
        .as_ref()
        .and_then(|c| c.location_constraint.as_ref())
        .map(|l| l.as_str().to_string())
        .unwrap_or_default();
    let location = if wanted.is_empty() { cx.state.cfg.site.read().region() } else { wanted };
    if is_valid_location(&cx.state.cfg, &location) { Ok(()) } else { Err(cx.deny(ERR_INVALID_REGION)) }
}

/// A bucket with object locking needs more permissions than a plain one: the lock configuration and the versioning it
/// switches on.
async fn require_lock_permissions(cx: &Cx) -> S3Result<()> {
    let auth = AuthCtx::of(cx.state);
    for action in [policy::PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION, policy::PUT_BUCKET_VERSIONING_ACTION] {
        if authorize_request_with(&auth, &cx.ctx, &cx.head, action).await != ERR_NONE {
            return Err(cx.deny(ERR_ACCESS_DENIED));
        }
    }
    Ok(())
}

/// The bucket event with the request and response elements the notification targets show.
async fn announce(cx: &Cx, bucket: &str, name: event::Name) {
    let mut sink = Sink::default();
    let w = &mut sink.headers;
    if let Some(info) = logger::get_req_info(&cx.ctx) {
        xhttp::hdr::set(w, xhttp::AMZ_REQUEST_ID, &info.request_id);
    }
    xhttp::hdr::set(w, xhttp::AMZ_REQUEST_HOST_ID, cx.state.rt.local_node_name_hex.read().clone());
    send_event_to(cx.state, EventArgs {
        event_name: name,
        bucket_name: bucket.to_string(),
        req_params: event_params(cx.state, &cx.ctx, &cx.head),
        resp_elements: extract_resp_elements(w),
        user_agent: cx.head.value("User-Agent"),
        host: handlers::get_source_ip(&cx.head.source()),
        ..Default::default()
    });
}

pub(crate) async fn head_bucket(req: S3Request<HeadBucketInput>) -> S3Result<S3Response<HeadBucketOutput>> {
    let cx = Cx::of("HeadBucket", &req, &req.input.bucket, "")?;
    cx.objects.get_bucket_info(&cx.ctx, &req.input.bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let region = non_empty(&cx.state.cfg.site.read().region()).unwrap_or_else(|| DEFAULT_REGION.to_string());
    Ok(S3Response::new(HeadBucketOutput { bucket_region: Some(region), ..Default::default() }))
}

/// The region the bucket lives in; the default region answers with an empty constraint (the S3 convention for us-east-1).
pub(crate) async fn get_bucket_location(
    req: S3Request<GetBucketLocationInput>,
) -> S3Result<S3Response<GetBucketLocationOutput>> {
    let cx = Cx::of("GetBucketLocation", &req, &req.input.bucket, "")?;
    cx.objects.get_bucket_info(&cx.ctx, &req.input.bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let region = cx.state.cfg.site.read().region();
    let location_constraint = (region != GLOBAL_SRV_DEFAULT_REGION).then(|| BucketLocationConstraint::from(region));
    Ok(S3Response::new(GetBucketLocationOutput { location_constraint }))
}

pub(crate) async fn delete_bucket(req: S3Request<DeleteBucketInput>) -> S3Result<S3Response<DeleteBucketOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucket", &req, &bucket, "")?;
    cx.objects.get_bucket_info(&cx.ctx, &bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let opts = DeleteBucketOptions {
        sr_delete_op: get_sr_bucket_delete_op(cx.state.repl.site_replication_sys.is_enabled()),
        ..Default::default()
    };
    if let Err(e) = cx.objects.delete_bucket(&cx.ctx, &bucket, opts).await {
        return Err(not_empty_hint(&cx, &bucket, &e).await);
    }
    cleanup_metadata(&cx, &bucket).await;
    announce(&cx, &bucket, event::BUCKET_REMOVED).await;
    Ok(S3Response::new(DeleteBucketOutput::default()))
}

/// The error of a failed delete; a bucket that still holds versions says so (a client sees no object in a listing).
async fn not_empty_hint(cx: &Cx, bucket: &str, e: &anyhow::Error) -> S3Error {
    let mut err = cx.fail(e);
    let versions = &cx.state.buckets.bucket_versioning_sys;
    if s3lite_errkit::find::<_, BucketNotEmpty>(e).is_some() && (versions.enabled(bucket).await || versions.suspended(bucket).await) {
        err.set_message("The bucket you tried to delete is not empty. You must delete all versions in the bucket.");
    }
    err
}

/// What outlives the bucket: its metadata on every node, the resync records of replication, the site replication hook.
async fn cleanup_metadata(cx: &Cx, bucket: &str) {
    cx.state.notify.notification_sys.delete_bucket_metadata(&cx.ctx, bucket).await;
    if let Some(pool) = cx.state.repl.replication_pool.get_value().await {
        pool.delete_resync_metadata(&cx.ctx, bucket).await;
    }
    repl_log_if(&cx.ctx, cx.state.repl.site_replication_sys.delete_bucket_hook(bucket, false).await, &[]);
}
