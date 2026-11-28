//! Items lowered out of `cmd/auth_handler/part_02_authenticate_request` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE};
use crate::cmd::{AuthCtx, ReqHead, TagCtx, get_condition_values_with_tags};
use std::collections::HashMap;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use std::ops::Deref;

pub async fn authorize_request_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action) -> APIErrorCode {
    authorize_request_with_existing_tags_with(auth, ctx, request_head, action, "").await
}

pub fn action_uses_object_version(action: policy::Action) -> bool {
    matches!(
        action,
        policy::DELETE_OBJECT_ACTION
            | policy::DELETE_OBJECT_VERSION_ACTION
            | policy::REPLICATE_DELETE_ACTION
            | policy::BYPASS_GOVERNANCE_RETENTION_ACTION
            | policy::GET_OBJECT_ACTION
            | policy::GET_OBJECT_VERSION_ACTION
            | policy::GET_OBJECT_ATTRIBUTES_ACTION
            | policy::GET_OBJECT_VERSION_ATTRIBUTES_ACTION
            | policy::GET_OBJECT_TAGGING_ACTION
            | policy::GET_OBJECT_VERSION_TAGGING_ACTION
            | policy::PUT_OBJECT_TAGGING_ACTION
            | policy::PUT_OBJECT_VERSION_TAGGING_ACTION
            | policy::DELETE_OBJECT_TAGGING_ACTION
            | policy::DELETE_OBJECT_VERSION_TAGGING_ACTION
    )
}

pub async fn authorize_request_with_existing_tags_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, existing_tags: &str) -> APIErrorCode {
    authorize_request_with_tags_with(auth, ctx, request_head, action, TagCtx { existing: existing_tags, request: None }).await
}

pub async fn authorize_request_with_tags_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, tags: TagCtx<'_>) -> APIErrorCode {
    authorize_head_with_tags(auth, ctx, request_head, action, tags).await
}

// What the authorization of one request reads: the caller (from the request info) and the object the action is on.
pub struct HeadAuthorization<'a, 'auth> {
    pub auth: &'a AuthCtx<'auth>,
    pub head: &'a ReqHead,
    pub tags: TagCtx<'a>,
    pub action: policy::Action,
    pub cred: auth::Credentials,
    pub owner: bool,
    pub region: String,
    pub bucket: String,
    pub object: String,
    pub version_id: String,
}

impl HeadAuthorization<'_, '_> {
    pub fn condition_values(&self, location_constraint: &str, credentials: &auth::Credentials) -> HashMap<String, Vec<String>> {
        let mut values = get_condition_values_with_tags(self.auth.iam, self.head, location_constraint, credentials, self.tags);
        if action_uses_object_version(self.action) {
            // DeleteObjects carries the effective version ID in each XML object,
            // not in the request query. Keep authorization scoped to that entry.
            if self.version_id.is_empty() {
                values.remove("versionid");
            } else {
                values.insert("versionid".to_string(), vec![self.version_id.clone()]);
            }
        }
        values
    }

    // Anonymous checks are not meant for ListAllBuckets action
    pub fn is_anonymous(&self) -> bool {
        self.action != policy::LIST_ALL_MY_BUCKETS_ACTION && self.cred.access_key.is_empty()
    }

    // Is the action allowed by the bucket policy (anonymous caller) or by the policies of the credential?
    pub async fn is_allowed(&self, action: policy::Action) -> bool {
        self.is_allowed_using(action, &self.auth.iam.iam_sys).await
    }

    async fn is_allowed_using(&self, action: policy::Action, iam: &(impl Deref<Target: RequestAuthorizer> + Sync)) -> bool {
        if self.is_anonymous() {
            return self.auth.buckets.policy_sys.is_allowed(policy::BucketPolicyArgs {
                account_name: self.cred.access_key.clone(),
                groups: self.cred.groups.clone(),
                action,
                bucket_name: self.bucket.clone(),
                condition_values: self.condition_values(&self.region, &auth::anonymous_credentials()),
                is_owner: false,
                object_name: self.object.clone(),
                ..Default::default()
            }).await;
        }
        iam.is_allowed(policy::Args {
            account_name: self.cred.access_key.clone(),
            groups: self.cred.groups.clone(),
            action,
            bucket_name: self.bucket.clone(),
            condition_values: self.condition_values("", &self.cred),
            object_name: self.object.clone(),
            is_owner: self.owner,
            claims: self.cred.claims.clone(),
            ..Default::default()
        }).await
    }

    pub async fn authorize(&self) -> APIErrorCode {
        self.authorize_using(&self.auth.iam.iam_sys).await
    }

    pub(crate) async fn authorize_using(&self, iam: &(impl Deref<Target: RequestAuthorizer> + Sync)) -> APIErrorCode {
        // Request is allowed return the appropriate access key.
        if self.is_allowed_using(self.action, iam).await {
            return ERR_NONE;
        }
        // In AWS S3 s3:ListBucket permission is same as s3:ListBucketVersions permission
        // verify as a fallback.
        if self.action == policy::LIST_BUCKET_VERSIONS_ACTION && self.is_allowed_using(policy::LIST_BUCKET_ACTION, iam).await {
            return ERR_NONE;
        }
        ERR_ACCESS_DENIED
    }
}

pub async fn authorize_head_with_tags(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, action: policy::Action, tags: TagCtx<'_>) -> APIErrorCode {
    HeadAuthorization::from_request(auth, ctx, head, action, tags).authorize().await
}

impl<'a, 'auth> HeadAuthorization<'a, 'auth> {
    pub(crate) fn from_request(auth: &'a AuthCtx<'auth>, ctx: &Ctx, head: &'a ReqHead, action: policy::Action, tags: TagCtx<'a>) -> Self {
        let req_info = logger::request_info(ctx);
        Self {
            auth,
            head,
            tags,
            action,
            cred: req_info.cred.get(),
            owner: req_info.owner.get(),
            region: req_info.region.get(),
            bucket: req_info.bucket_name.get(),
            object: req_info.object_name.get(),
            version_id: req_info.version_id.get(),
        }
    }
}
