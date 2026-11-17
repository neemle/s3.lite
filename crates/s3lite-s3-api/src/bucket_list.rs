//! ListBuckets: the buckets the caller may see (all of them with `s3:ListAllMyBuckets`, else the ones its policies let it
//! list or locate), with the paging and filter parameters of the current S3 API.
use crate::access::Caller;
use crate::convert::{non_empty, ts};
use crate::ctx::Cx;
use crate::list_common::owner;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{authorizeRequestWith, getConditionValues, AuthCtx};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::{ErrAccessDenied, ErrNone};
use s3s::dto::{Bucket, ListBucketsInput, ListBucketsOutput};
use s3s::{s3_error, S3Request, S3Response, S3Result};

/// The most buckets one answer may hold (the S3 API's own limit of `max-buckets`).
const MAX_BUCKETS: i32 = 10_000;

pub(crate) async fn list_buckets(req: S3Request<ListBucketsInput>) -> S3Result<S3Response<ListBucketsOutput>> {
    let cx = Cx::of("ListBuckets", &req, "", "")?;
    let caller = req.extensions.get::<Caller>().cloned().ok_or_else(|| cx.deny(ErrAccessDenied))?;
    let page = Paging::of(&req.input)?;
    let code = authorizeRequestWith(&AuthCtx::of(cx.state), &cx.ctx, &cx.shim, policy::ListAllMyBucketsAction).await;
    if code != ErrNone && code != ErrAccessDenied {
        return Err(cx.deny(code));
    }
    let mut all = cx.objects.ListBuckets(&cx.ctx, BucketOptions::default()).await.map_err(|e| cx.fail(&e))?;
    if code == ErrAccessDenied {
        all = visible(&cx, &caller, all).await;
        if all.is_empty() {
            return Err(cx.deny(ErrAccessDenied));
        }
    }
    Ok(S3Response::new(output(&cx, &page, all)))
}

/// The filter and paging parameters of the request.
struct Paging {
    prefix: String,
    region: String,
    after: String,
    max: usize,
}

impl Paging {
    fn of(i: &ListBucketsInput) -> S3Result<Paging> {
        let max = i.max_buckets.unwrap_or(MAX_BUCKETS);
        if !(1..=MAX_BUCKETS).contains(&max) {
            return Err(s3_error!(InvalidArgument, "max-buckets must be between 1 and 10000"));
        }
        Ok(Paging {
            prefix: i.prefix.clone().unwrap_or_default(),
            region: i.bucket_region.clone().unwrap_or_default(),
            after: i.continuation_token.clone().unwrap_or_default(),
            max: max as usize,
        })
    }

    /// The buckets of this page in name order and the token of the next page (the last name of this one).
    fn select(&self, mut all: Vec<BucketInfo>, region: &str) -> (Vec<BucketInfo>, Option<String>) {
        if !self.region.is_empty() && self.region != region {
            return (Vec::new(), None);
        }
        all.sort_by(|a, b| a.Name.cmp(&b.Name));
        let mut rest: Vec<BucketInfo> =
            all.into_iter().filter(|b| b.Name.starts_with(&self.prefix) && b.Name > self.after).collect();
        let more = rest.len() > self.max;
        rest.truncate(self.max);
        let next = more.then(|| rest.last().map(|b| b.Name.clone())).flatten();
        (rest, next)
    }
}

fn output(cx: &Cx, page: &Paging, all: Vec<BucketInfo>) -> ListBucketsOutput {
    let region = non_empty(&cx.state.cfg.site.read().Region()).unwrap_or_else(|| "us-east-1".to_string());
    let (shown, next) = page.select(all, &region);
    let buckets = shown
        .iter()
        .map(|b| Bucket {
            name: Some(b.Name.clone()),
            creation_date: Some(ts(&b.Created)),
            bucket_region: Some(region.clone()),
            ..Default::default()
        })
        .collect();
    ListBucketsOutput {
        buckets: Some(buckets),
        owner: Some(owner()),
        prefix: non_empty(&page.prefix),
        continuation_token: next,
    }
}

/// The buckets the policies of the caller let it list (or locate) when it may not list all of them. The conditions of such a
/// policy see the listing of the whole namespace (`s3:prefix` empty, `s3:delimiter` the slash).
async fn visible(cx: &Cx, caller: &Caller, all: Vec<BucketInfo>) -> Vec<BucketInfo> {
    let Some(iam) = cx.state.iam.iam_sys.read().clone() else { return Vec::new() };
    let mut shim = cx.shim.clone();
    shim.Header.Set("prefix", "");
    shim.Header.Set("delimiter", "/");
    let args = |bucket: &str, action: policy::Action| policy::Args {
        AccountName: caller.cred.AccessKey.clone(),
        Groups: caller.cred.Groups.clone(),
        Action: action,
        BucketName: bucket.to_string(),
        ConditionValues: getConditionValues(&cx.state.iam, &shim, "", &caller.cred),
        IsOwner: caller.owner,
        ObjectName: String::new(),
        Claims: caller.cred.Claims.clone(),
        ..Default::default()
    };
    let mut out = Vec::new();
    for b in all {
        if iam.IsAllowed(args(&b.Name, policy::ListBucketAction)).await || iam.IsAllowed(args(&b.Name, policy::GetBucketLocationAction)).await {
            out.push(b);
        }
    }
    out
}
