use super::*;
use crate::iam_sys::test_support::app_with_memory_iam;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::{AppState, AuthCtx, BucketPolicyQueries, IAMSys, MappedPolicyKey, ObjRef, REG_USER, ReqHead, TagCtx};
use http::{HeaderMap, Method};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{InsufficientReadQuorum, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use std::sync::Arc;
use reqwest::dns::{Name, Resolve, Resolving};
use std::future::ready;
use crate::iam_sys::new_iam_handle;
use crate::internal::auth;
use crate::internal::config::policy::plugin;
use crate::pkg::net::parse_httpurl;

mod unread_tag_version_grants;
mod tag_conditions_and_potential_grants;

struct ReportsPolicy(Arc<policy::BucketPolicy>);

s3lite_service_core::impl_hub_any!(ReportsPolicy);

#[async_trait::async_trait]
impl BucketPolicyQueries for ReportsPolicy {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Arc<policy::BucketPolicy>> {
        anyhow::ensure!(bucket == "reports", "no policy for {bucket}");
        Ok(self.0.clone())
    }

    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        args.bucket_name == "reports" && self.0.is_allowed(&args)
    }
}

fn local_bucket_policy(document: &[u8]) -> AppState {
    let app = AppState::new();
    let policy = policy::parse_bucket_policy_config(document, "reports").unwrap();
    *app.buckets.policy_sys.write() = Some(Arc::new(ReportsPolicy(Arc::new(policy))));
    app
}

fn anonymous_report_request() -> (Ctx, ReqHead) {
    let request = ReqHead::new(
        &Method::GET, &"/reports/daily.csv".parse().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true,
    );
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let info = request_info(&ctx);
    info.set_bucket_name("reports".to_owned());
    info.set_object_name("daily.csv".to_owned());
    (ctx, request)
}

async fn named_reader_with_tag_policy() -> (&'static AppState, Arc<IAMSys>) {
    let (app, iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-iam-tag-reader-key".to_owned(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, "reports-auditor", request).await.unwrap();
    let definition = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}},
        {"Effect":"Deny","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"private"}}}
    ]}"#).unwrap();
    iam.set_policy(&ctx, "auditor-tag-policy", definition).await.unwrap();
    let key = MappedPolicyKey { name: "reports-auditor", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "auditor-tag-policy").await.unwrap();
    (app, iam)
}

const REPORTS_ALLOW_ON_TAG: &[u8] = br#"{"Version":"2012-10-17","Statement":[{
    "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
    "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
}]}"#;

fn identity_backed_bucket_policy(document: &[u8]) -> &'static AppState {
    let app = Box::leak(Box::new(local_bucket_policy(document)));
    let auth = AuthCtx::of(app);
    *app.iam.iam_sys.write() = Some(new_iam_handle(auth));
    app
}

pub(super) struct UnreachableAuthorizationEndpoint;

impl Resolve for UnreachableAuthorizationEndpoint {
    fn resolve(&self, name: Name) -> Resolving {
        assert_eq!(name.as_str(), "authorization.invalid");
        Box::pin(ready(Err(std::io::Error::other("authorization endpoint unavailable").into())))
    }
}

const REPORTS_DENY_READ: &[u8] = br#"{"Version":"2012-10-17","Statement":[{
    "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"
}]}"#;
