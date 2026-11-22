use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_service_core::cmd::IAMSys;
use s3lite_service_core::cmd::INHERITED_POLICY_TYPE;
use s3lite_types::domain::types::IamError;
use s3lite_service_core::cmd::ObjRef;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::SESSION_POLICY_NAME_EXTRACTED;
use s3lite_service_core::cmd::TagCtx;
use s3lite_service_core::cmd::authorize_request_with_tags_with;
use s3lite_service_core::cmd::authorize_versioned_request_with_existing_tags;
use s3lite_service_core::cmd::authorize_versioned_request_with_tag_candidates;
use s3lite_service_core::cmd::get_condition_values;
use s3lite_service_core::cmd::iam_policy_claim_name_sa;
use s3lite_types::reloc::iam::new_mapped_policy;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::arn;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;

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


impl IAMSys {
    // The names of the policies that apply to the credential; none when they cannot be determined.
    async fn explicit_deny_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        let name = if derived { &cred.parent_user } else { &cred.access_key };
        let store = self.store();
        let cache = store.rlock();
        let role_arn = (policy::Args { claims: cred.claims.clone(), ..Default::default() }).get_role_arn();
        if *name == self.auth.iam.active_cred.read().access_key {
            return Some(Vec::new());
        }
        if derived && !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn).ok()?;
            return Some(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let no_such_policy = IamError::NoSuchPolicy.to_string();
        let mut names = match cache.policy_db_get(&*store, name, false, false).await {
            Ok((names, _)) => names,
            Err(error) if error.to_string() == no_such_policy => Vec::new(),
            Err(_) => return None,
        };
        let groups = match cache.policy_db_get_groups(&*store, !names.is_empty(), &cred.groups).await {
            Ok(groups) => groups,
            Err(error) if error.to_string() == no_such_policy => Vec::new(),
            Err(_) => return None,
        };
        names.extend(groups);
        if derived && names.is_empty() {
            let (claims, _) = policy::get_policies_from_claims(&cred.claims, &self.iam_policy_claim_name_open_id());
            names = claims.to_slice();
        }
        Some(names)
    }

    pub async fn policy_sets_for_explicit_deny(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.explicit_deny_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        if !names.is_empty()
            && let Ok((available, merged)) = self.store().merge_all_policies(&names.join(",")).await
                && !available.is_empty() {
                    sets[0].push(merged);
                }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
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







pub async fn authorize_versioned_request_with_potential_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, what: (policy::Action, &str)) -> APIErrorCode {
    let s3_err = authorize_versioned_request_with_existing_tags(auth, ctx, request_head, what, "").await;
    if s3_err == ERR_NONE {
        return ERR_NONE;
    }
    authorize_versioned_request_with_tag_candidates(auth, ctx, request_head, what, s3_err).await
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
    let Ok(bucket_policy) = auth.buckets.policy_sys.get_value(bucket).await else {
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
    for policies in auth.iam.iam_sys.policy_sets_for_explicit_deny(credentials).await {
        let set_allows = policies.iter().flat_map(|policy| policy.statements.iter()).filter(|statement| statement.effect == policy::ALLOW).any(|statement| {
            let mut probe = statement.clone();
            probe.conditions = Default::default();
            probe.is_allowed(&args)
        });
        if !policies.is_empty() && !set_allows {
            return false;
        }
        let root_access_key = auth.iam.active_cred.read().access_key.clone();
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
    if auth.iam.authz_plugin().is_some() || !auth.iam.iam_sys.initialized() {
        return true;
    }
    credentials_could_allow(auth, request_head, &credentials, action, target).await
}
