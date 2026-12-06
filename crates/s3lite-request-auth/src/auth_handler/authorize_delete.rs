use crate::internal::http as xhttp;
use crate::cmd::{
    AuthCtx, ReqHead, TagCtx, authorize_head_with_tags, authorize_request_with,
    get_claims_from_token_with_secret_with, get_condition_values_with_tags,
};
use anyhow::Result;
use std::collections::HashMap;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE};
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use crate::auth_handler::put_caller::PutCaller;
use crate::lowered::HeadAuthorization;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use std::ops::Deref;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.





















// Fetch claims in the security token returned by the client.
pub fn get_claims_from_token_with(auth: &AuthCtx<'_>, token: &str) -> Result<HashMap<String, serde_json::Value>> {
    let jwt_claims = get_claims_from_token_with_secret_with(auth, token, &auth.iam.active_cred.read().secret_key)?;
    Ok(jwt_claims.map().into_iter().collect())
}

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
    authorize_replication_delete_using(auth, ctx, request_head, &auth.iam.iam_sys).await
}

async fn authorize_replication_delete_using(
    auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, iam: &(impl Deref<Target: RequestAuthorizer> + Sync),
) -> APIErrorCode {
    let s3_err = HeadAuthorization::from_request(auth, ctx, request_head, policy::DELETE_OBJECT_ACTION, TagCtx::default())
        .authorize_using(iam)
        .await;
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
    let allowed = iam.is_allowed(policy::Args {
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

pub async fn is_put_action_allowed_caller_with(auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action, caller: PutCaller<'_>) -> APIErrorCode {
    is_put_action_allowed_caller_using(auth, request_head, action, caller, &auth.iam.iam_sys).await
}

async fn is_put_action_allowed_caller_using(
    auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action, caller: PutCaller<'_>,
    iam: &(impl Deref<Target: RequestAuthorizer> + Sync),
) -> APIErrorCode {
    // Do not check for PutObjectRetentionAction permission,
    // if neither retention values nor a replica retention revision are set.
    // Can happen when bucket has default lock config set
    if action == policy::PUT_OBJECT_RETENTION_ACTION &&
        xhttp::hdr::get(&request_head.headers, xhttp::AMZ_OBJECT_LOCK_MODE).is_empty() &&
        xhttp::hdr::get(&request_head.headers, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE).is_empty() &&
        xhttp::hdr::get(&request_head.headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get()).is_empty() {
        return ERR_NONE;
    }

    let allowed = if caller.cred.access_key.is_empty() {
        caller.anonymous_allowed(auth, request_head, action).await
    } else {
        caller.credentials_allowed(auth, request_head, action, iam).await
    };
    if allowed { ERR_NONE } else { ERR_ACCESS_DENIED }
}

#[cfg(test)]
mod strict_unit_tests;
