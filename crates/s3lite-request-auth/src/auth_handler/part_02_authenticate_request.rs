use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::TagCtx;
use s3lite_service_core::cmd::authorize_head_with_tags;
use s3lite_service_core::cmd::authorize_request_with;
use s3lite_service_core::cmd::get_condition_values_with_tags;
use std::collections::HashMap;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;



// authorizeBucketRequest authorizes a bucket action, such as s3:ListBucket,
// on the bucket of a request made for one of its objects.
pub async fn authorize_bucket_request_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action) -> APIErrorCode {
    let req_info = logger::request_info(ctx);
    let object_name = req_info.object_name.get();
    req_info.set_object_name(String::new());
    scopeguard::defer! { req_info.set_object_name(object_name); }
    authorize_request_with(auth, ctx, request_head, action).await
}


pub fn delete_object_action(version_id: &str) -> policy::Action {
    if !version_id.is_empty() {
        return policy::DELETE_OBJECT_VERSION_ACTION;
    }
    policy::DELETE_OBJECT_ACTION
}




// authorizeHeadWith: authorizeRequestWith for a request given as plain data.
pub async fn authorize_head_with(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, action: policy::Action) -> APIErrorCode {
    authorize_head_with_tags(auth, ctx, head, action, TagCtx::default()).await
}




// authorizeReplicationDelete preserves the established target-credential
// contract for trusted replication: DeleteObject and ReplicateDelete must be
// allowed, while an explicit DeleteObjectVersion deny still blocks a named
// version. Ordinary S3 requests never use this compatibility path.
pub async fn authorize_replication_delete_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead) -> APIErrorCode {
    let s3_err = authorize_request_with(auth, ctx, request_head, policy::DELETE_OBJECT_ACTION).await;
    if s3_err != ERR_NONE {
        return s3_err;
    }
    let req_info = logger::request_info(ctx);
    let version_id = req_info.version_id.get();
    if version_id.is_empty() {
        return ERR_NONE;
    }
    let credentials = req_info.cred.get();
    let mut values = get_condition_values_with_tags(auth.iam, request_head, "", &credentials, TagCtx::default());
    values.insert("versionid".to_string(), vec![version_id]);
    let allowed = auth.iam.iam_sys.is_allowed(policy::Args {
        account_name: credentials.access_key.clone(),
        groups: credentials.groups.clone(),
        action: policy::DELETE_OBJECT_VERSION_ACTION,
        bucket_name: req_info.bucket_name.get(),
        condition_values: values,
        object_name: req_info.object_name.get(),
        is_owner: req_info.owner.get(),
        claims: credentials.claims.clone(),
        deny_only: true,
        ..Default::default()
    }).await;
    if allowed { ERR_NONE } else { ERR_ACCESS_DENIED }
}
