//! Bucket operations: CreateBucket, HeadBucket, DeleteBucket and ListBuckets.
use s3lite_types::reloc::api_errors::{ErrInvalidRegion};
use crate::access::Caller;
use crate::convert::ts;
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions};
use s3lite_services::cmd::{app, getConditionValues, getSRBucketDeleteOp, isValidLocation, replLogIf};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::BucketInfo;
use s3s::dto::{
    Bucket, CreateBucketInput, CreateBucketOutput, DeleteBucketInput, DeleteBucketOutput, HeadBucketInput,
    HeadBucketOutput, ListBucketsInput, ListBucketsOutput, Owner,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn create_bucket(req: S3Request<CreateBucketInput>) -> S3Result<S3Response<CreateBucketOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("PutBucket", &req, &bucket, "")?;
    check_location(&req.input)?;
    let opts = MakeBucketOptions::default();
    cx.objects.MakeBucket(&cx.ctx, &bucket, opts.clone()).await.map_err(|e| cx.fail(&e))?;
    let state = app();
    state.notify.notification_sys.LoadBucketMetadata(&s3lite_kernel::domain::kernel::global_context::GlobalContext, &bucket).await;
    let _ = state.repl.site_replication_sys.MakeBucketHook(&bucket, opts).await;
    let out = CreateBucketOutput { location: Some(format!("/{}", bucket)), ..Default::default() };
    Ok(S3Response::new(out))
}

/// The location constraint must name the region of the deployment (empty means the default region).
fn check_location(input: &CreateBucketInput) -> S3Result<()> {
    let wanted = input
        .create_bucket_configuration
        .as_ref()
        .and_then(|c| c.location_constraint.as_ref())
        .map(|l| l.as_str().to_string())
        .unwrap_or_default();
    let location = if wanted.is_empty() { app().cfg.site.read().Region() } else { wanted };
    if isValidLocation(&app().cfg, &location) { Ok(()) } else { Err(from_code(ErrInvalidRegion)) }
}

pub(crate) async fn head_bucket(req: S3Request<HeadBucketInput>) -> S3Result<S3Response<HeadBucketOutput>> {
    let cx = Cx::of("HeadBucket", &req, &req.input.bucket, "")?;
    cx.objects.GetBucketInfo(&cx.ctx, &req.input.bucket, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(HeadBucketOutput::default()))
}

pub(crate) async fn delete_bucket(req: S3Request<DeleteBucketInput>) -> S3Result<S3Response<DeleteBucketOutput>> {
    let bucket = req.input.bucket.clone();
    let cx = Cx::of("DeleteBucket", &req, &bucket, "")?;
    let state = app();
    let opts = DeleteBucketOptions {
        SRDeleteOp: getSRBucketDeleteOp(state.repl.site_replication_sys.isEnabled()),
        ..Default::default()
    };
    cx.objects.DeleteBucket(&cx.ctx, &bucket, opts).await.map_err(|e| cx.fail(&e))?;
    forget_bucket(&cx, &bucket).await;
    Ok(S3Response::with_status(DeleteBucketOutput::default(), http::StatusCode::NO_CONTENT))
}

/// What the old handler did once the bucket was gone: the nodes drop the cached bucket metadata (a stale entry makes the
/// bucket look alive to the site replication checks), the resync state goes and the other sites hear of the delete.
async fn forget_bucket(cx: &Cx, bucket: &str) {
    let state = cx.state;
    state.notify.notification_sys.DeleteBucketMetadata(&cx.ctx, bucket).await;
    if let Some(pool) = state.repl.replication_pool.Get().await {
        pool.deleteResyncMetadata(&cx.ctx, bucket).await;
    }
    replLogIf(&cx.ctx, state.repl.site_replication_sys.DeleteBucketHook(bucket, false).await, &[]);
}

pub(crate) async fn list_buckets(req: S3Request<ListBucketsInput>) -> S3Result<S3Response<ListBucketsOutput>> {
    let cx = Cx::of("ListBuckets", &req, "", "")?;
    let caller = req.extensions.get::<Caller>().cloned().ok_or_else(|| from_code(s3lite_services::cmd::ErrAccessDenied))?;
    let all = cx.objects.ListBuckets(&cx.ctx, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let allowed = visible(&cx, &caller, all).await;
    let buckets: Vec<Bucket> = allowed
        .iter()
        .map(|b| Bucket { name: Some(b.Name.clone()), creation_date: Some(ts(&b.Created)), ..Default::default() })
        .collect();
    let owner = Owner { id: Some(s3lite_services::cmd::globalSrvDefaultOwnerID.to_string()), display_name: Some("minio".to_string()) };
    Ok(S3Response::new(ListBucketsOutput { buckets: Some(buckets), owner: Some(owner), ..Default::default() }))
}

/// The buckets the caller may list: all of them with `s3:ListAllMyBuckets`, else the ones it may `s3:ListBucket`.
async fn visible(cx: &Cx, caller: &Caller, all: Vec<BucketInfo>) -> Vec<BucketInfo> {
    let iam = app().iam.iam_sys.read().clone();
    let Some(iam) = iam else { return Vec::new() };
    let args = |bucket: &str, action: policy::Action| policy::Args {
        AccountName: caller.cred.AccessKey.clone(),
        Groups: caller.cred.Groups.clone(),
        Action: action,
        BucketName: bucket.to_string(),
        ConditionValues: getConditionValues(&app().iam, &cx.shim, "", &caller.cred),
        IsOwner: caller.owner,
        ObjectName: String::new(),
        Claims: caller.cred.Claims.clone(),
        ..Default::default()
    };
    if iam.IsAllowed(args("", policy::ListAllMyBucketsAction)).await {
        return all;
    }
    let mut out = Vec::new();
    for b in all {
        if iam.IsAllowed(args(&b.Name, policy::ListBucketAction)).await
            || iam.IsAllowed(args(&b.Name, policy::GetBucketLocationAction)).await
        {
            out.push(b);
        }
    }
    out
}
