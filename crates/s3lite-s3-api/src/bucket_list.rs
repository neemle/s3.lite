//! ListBuckets: the buckets the caller may see (all of them with `s3:ListAllMyBuckets`, else the ones its policies let it
//! list or locate), with the paging and filter parameters of the current S3 API.
use crate::access::Caller;
use crate::convert::{non_empty, ts};
use crate::ctx::Cx;
use crate::list_common::owner;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{authorize_request_with, get_condition_values, AuthCtx};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use s3s::dto::{Bucket, ListBucketsInput, ListBucketsOutput};
use s3s::{s3_error, S3Request, S3Response, S3Result};

/// The most buckets one answer may hold (the S3 API's own limit of `max-buckets`).
const MAX_BUCKETS: i32 = 10_000;

pub(crate) async fn list_buckets(request: S3Request<ListBucketsInput>) -> S3Result<S3Response<ListBucketsOutput>> {
    let context = Cx::of(&request);
    // the access hook puts the caller there (an anonymous one for a request without credentials)
    let caller = request.extensions.get::<Caller>().cloned().expect("the access hook put the caller");
    let page = Paging::of(&request.input)?;
    let code = authorize_request_with(&AuthCtx::of(context.state), &context.ctx, &context.head, policy::LIST_ALL_MY_BUCKETS_ACTION).await;
    if code != ERR_NONE && code != ERR_ACCESS_DENIED {
        return Err(context.deny(code));
    }
    let mut all = context.objects.list_buckets(&context.ctx, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    if code == ERR_ACCESS_DENIED {
        all = visible(&context, &caller, all).await;
        if all.is_empty() {
            return Err(context.deny(ERR_ACCESS_DENIED));
        }
    }
    Ok(S3Response::new(output(&context, &page, all)))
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
        all.sort_by(|left, right| left.name.cmp(&right.name));
        let mut rest: Vec<BucketInfo> =
            all.into_iter().filter(|bucket| bucket.name.starts_with(&self.prefix) && bucket.name > self.after).collect();
        let more = rest.len() > self.max;
        rest.truncate(self.max);
        let next = more.then(|| rest.last().map(|bucket| bucket.name.clone())).flatten();
        (rest, next)
    }
}

fn output(context: &Cx, page: &Paging, all: Vec<BucketInfo>) -> ListBucketsOutput {
    let region = non_empty(&context.host.site.snapshot().region()).unwrap_or_else(|| "us-east-1".to_string());
    let (shown, next) = page.select(all, &region);
    let buckets = shown
        .iter()
        .map(|bucket| Bucket {
            name: Some(bucket.name.clone()),
            creation_date: Some(ts(&bucket.created)),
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

/// The buckets the policies of the caller let it list (or locate) when it may not list all of them. The request carries no
/// `prefix` or `delimiter`, so the conditions of such a policy see no value of `s3:prefix` and `s3:delimiter`.
async fn visible(context: &Cx, caller: &Caller, all: Vec<BucketInfo>) -> Vec<BucketInfo> {
    let Some(iam) = context.state.iam.iam_sys.read().clone() else { return Vec::new() };
    let args = |bucket: &str, action: policy::Action| policy::Args {
        account_name: caller.cred.access_key.clone(),
        groups: caller.cred.groups.clone(),
        action: action,
        bucket_name: bucket.to_string(),
        condition_values: get_condition_values(&context.state.iam, &context.head, "", &caller.cred),
        is_owner: caller.owner,
        object_name: String::new(),
        claims: caller.cred.claims.clone(),
        ..Default::default()
    };
    let mut out = Vec::new();
    for bucket in all {
        if iam.is_allowed(args(&bucket.name, policy::LIST_BUCKET_ACTION)).await || iam.is_allowed(args(&bucket.name, policy::GET_BUCKET_LOCATION_ACTION)).await {
            out.push(bucket);
        }
    }
    out
}
