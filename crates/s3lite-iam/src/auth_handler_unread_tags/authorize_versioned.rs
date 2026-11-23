use crate::*;
use crate::prelude::*;
use crate::internal::{auth, logger};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use crate::auth_handler_unread_tags::object_tags::policy_existing_object_tags_with;
use crate::auth_handler_unread_tags::explicit_deny_check::ExplicitDenyCheck;

// Copyright (c) 2026 Denis Babchuk
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program. If not, see <http://www.gnu.org/licenses/>.















pub async fn with_scoped_req_object<Fut: std::future::Future<Output = APIErrorCode>>(ctx: &Ctx, bucket: &str, object: &str, version_id: &str, fn_: impl FnOnce() -> Fut) -> APIErrorCode {
    let req_info = logger::request_info(ctx);
    let (prev_bucket, prev_object, prev_vid) = (req_info.bucket_name.get(), req_info.object_name.get(), req_info.version_id.get());
    req_info.set_bucket_name(bucket.to_string());
    req_info.set_object_name(object.to_string());
    req_info.set_version_id(version_id.to_string());
    scopeguard::defer! {
        req_info.set_bucket_name(prev_bucket);
        req_info.set_object_name(prev_object);
        req_info.set_version_id(prev_vid);
    }
    fn_().await
}

pub fn object_version_action(base: policy::Action, version_id: &str) -> (policy::Action, bool) {
    if version_id.is_empty() {
        return (base, false);
    }
    match base {
        policy::GET_OBJECT_ACTION => (policy::GET_OBJECT_VERSION_ACTION, true),
        policy::GET_OBJECT_TAGGING_ACTION => (policy::GET_OBJECT_VERSION_TAGGING_ACTION, true),
        policy::PUT_OBJECT_TAGGING_ACTION => (policy::PUT_OBJECT_VERSION_TAGGING_ACTION, true),
        policy::DELETE_OBJECT_TAGGING_ACTION => (policy::DELETE_OBJECT_VERSION_TAGGING_ACTION, true),
        _ => (base, false),
    }
}

// The session policy that a temporary or service account credential carries in its claims.
pub fn session_policy_of(cred: &auth::Credentials, derived: bool) -> Option<policy::Policy> {
    let inherits_parent_policy = !cred.is_temp() && cred.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()) == Some(INHERITED_POLICY_TYPE);
    if !derived || inherits_parent_policy {
        return None;
    }
    let encoded = cred.claims.get(SESSION_POLICY_NAME_EXTRACTED.as_str()).and_then(|claim| claim.as_str())?;
    policy::parse_config(&mut std::io::Cursor::new(encoded.as_bytes())).ok()
}

pub async fn is_action_explicitly_denied_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, tags: TagCtx<'_>) -> bool {
    let req_info = logger::request_info(ctx);
    if req_info.owner.get() {
        return false;
    }
    let cred = req_info.cred.get();
    let check = ExplicitDenyCheck {
        auth,
        request_head,
        action,
        tags,
        bucket: req_info.bucket_name.get(),
        object: req_info.object_name.get(),
        version_id: req_info.version_id.get(),
        region: req_info.region.get(),
    };
    if cred.access_key.is_empty() {
        return check.denied_for_anonymous().await;
    }
    check.denied_for_credentials(&cred).await
}

pub async fn authorize_versioned_request_with_tags_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str), tags: TagCtx<'_>) -> APIErrorCode {
    let (base_action, version_id) = what;
    let req_info = logger::request_info(ctx);
    let prev_vid = req_info.version_id.get();
    req_info.set_version_id(version_id.to_string());
    scopeguard::defer! { req_info.set_version_id(prev_vid); }

    let (ver_action, ok) = object_version_action(base_action, version_id);
    if ok {
        if authorize_request_with_tags_with(auth, ctx, request_head, ver_action, tags).await == ERR_NONE {
            return ERR_NONE;
        }
        if is_action_explicitly_denied_with(auth, ctx, request_head, ver_action, tags).await {
            return ERR_ACCESS_DENIED;
        }
    }
    authorize_request_with_tags_with(auth, ctx, request_head, base_action, tags).await
}

pub async fn authorize_versioned_request_with_existing_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str), existing_tags: &str) -> APIErrorCode {
    authorize_versioned_request_with_tags_with(auth, ctx, request_head, what, TagCtx { existing: existing_tags, request: None }).await
}

pub async fn authorize_versioned_request_with_unread_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str), read_err: impl std::borrow::Borrow<Error>) -> APIErrorCode {
    let s3_err = authorize_versioned_request_with_existing_tags(auth, ctx, request_head, what, "").await;
    if s3_err == ERR_NONE || to_api_error(ctx, read_err).http_status_code < http_status(::http::StatusCode::INTERNAL_SERVER_ERROR) {
        return s3_err;
    }
    authorize_versioned_request_with_tag_candidates(auth, ctx, request_head, what, s3_err).await
}

pub async fn authorize_versioned_request_with_potential_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str)) -> APIErrorCode {
    let s3_err = authorize_versioned_request_with_existing_tags(auth, ctx, request_head, what, "").await;
    if s3_err == ERR_NONE {
        return ERR_NONE;
    }
    authorize_versioned_request_with_tag_candidates(auth, ctx, request_head, what, s3_err).await
}

pub async fn authorize_versioned_request_with_tag_candidates(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str), s3_err: APIErrorCode) -> APIErrorCode {
    let (base_action, version_id) = what;
    let req_info = logger::request_info(ctx);
    let prev_vid = req_info.version_id.get();
    req_info.set_version_id(version_id.to_string());
    scopeguard::defer! { req_info.set_version_id(prev_vid); }

    let mut candidates = policy_existing_object_tags_with(auth, ctx, request_head, base_action).await;
    let (ver_action, ok) = object_version_action(base_action, version_id);
    if ok {
        candidates.extend(policy_existing_object_tags_with(auth, ctx, request_head, ver_action).await);
    }
    candidates.dedup();
    for existing_tags in candidates.iter() {
        if authorize_versioned_request_with_existing_tags(auth, ctx, request_head, what, existing_tags).await == ERR_NONE {
            return ERR_NONE;
        }
    }
    s3_err
}

// Authorizes the action on the object with the request's names temporarily replaced by the target's.
// TODO(port): withScopedReqObject takes a sync closure; the async authorizeRequestWithTags is inlined here
async fn authorize_on_target(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, target: ObjRef<'_>) -> APIErrorCode {
    let ObjRef { bucket, object } = target;
    let req_info = logger::request_info(ctx);
    let empty_tags = String::new();
    let previous = (req_info.bucket_name.get(), req_info.object_name.get(), req_info.version_id.get());
    req_info.set_bucket_name(bucket.to_string());
    req_info.set_object_name(object.to_string());
    req_info.set_version_id(String::new());
    let result = authorize_request_with_tags_with(auth, ctx, request_head, action, TagCtx { existing: "", request: Some(&empty_tags) }).await;
    req_info.set_bucket_name(previous.0);
    req_info.set_object_name(previous.1);
    req_info.set_version_id(previous.2);
    result
}

// Would the statement allow the action if its conditions were ignored?
fn statement_could_allow(statement: &policy::BPStatement, args: &policy::BucketPolicyArgs) -> bool {
    let mut probe = statement.clone();
    probe.conditions = Default::default();
    probe.is_allowed(args)
}

// Does any Allow statement of the bucket policy match the anonymous request, ignoring conditions?
async fn anonymous_could_allow(auth: &AuthCtx<'_>, request_head: &ReqHead, req_info: &logger::ReqInfo, action: policy::Action, target: ObjRef<'_>) -> bool {
    let ObjRef { bucket, object } = target;
    let Ok(bucket_policy) = auth.policy_sys().get_value(bucket).await else {
        return false;
    };
    let values = get_condition_values(auth.iam, request_head, &req_info.region.get(), &auth::anonymous_credentials());
    let args = policy::BucketPolicyArgs { action, bucket_name: bucket.to_string(), object_name: object.to_string(), condition_values: values, ..Default::default() };
    bucket_policy.statements.iter().filter(|statement| statement.effect == policy::ALLOW).any(|statement| statement_could_allow(statement, &args))
}

// Does any policy set of the credential hold a grant for the action, ignoring conditions? A set with no policies counts
// only for the root credential and its children.
async fn credentials_could_allow(auth: &AuthCtx<'_>, request_head: &ReqHead, credentials: &auth::Credentials, action: policy::Action, target: ObjRef<'_>) -> bool {
    let ObjRef { bucket, object } = target;
    let values = get_condition_values(auth.iam, request_head, "", credentials);
    let args = policy::Args {
        account_name: credentials.access_key.clone(),
        groups: credentials.groups.clone(),
        action,
        bucket_name: bucket.to_string(),
        object_name: object.to_string(),
        condition_values: values,
        claims: credentials.claims.clone(),
        ..Default::default()
    };
    for policies in auth.iam_sys().policy_sets_for_explicit_deny(credentials).await {
        let set_allows = policies.iter().flat_map(|policy| policy.statements.iter()).filter(|statement| statement.effect == policy::ALLOW).any(|statement| {
            let mut probe = statement.clone();
            probe.conditions = Default::default();
            probe.is_allowed(&args)
        });
        if !policies.is_empty() && !set_allows {
            return false;
        }
        let root_access_key = auth.active_cred().read().access_key.clone();
        if policies.is_empty() && credentials.parent_user != root_access_key && credentials.access_key != root_access_key {
            return false;
        }
    }
    true
}

// canPotentiallyAllowAction reports whether the authenticated caller has any
// grant capable of allowing action on bucket/object once condition values
// (such as copied source tags on CopyObject) are resolved.
pub async fn can_potentially_allow_action_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, target: ObjRef<'_>) -> bool {
    let req_info = logger::request_info(ctx);
    if authorize_on_target(auth, ctx, request_head, action, target).await == ERR_NONE || req_info.owner.get() {
        return true;
    }
    let credentials = req_info.cred.get();
    if credentials.access_key.is_empty() {
        return anonymous_could_allow(auth, request_head, &req_info, action, target).await;
    }
    if auth.authz_plugin().is_some() || !auth.iam_sys().initialized() {
        return true;
    }
    credentials_could_allow(auth, request_head, &credentials, action, target).await
}
