//! Items lowered out of `cmd/auth_handler_unread_tags/part_01_with_scoped_req_object` so that the crates form a DAG (services split, phase A).

use crate::cmd::INHERITED_POLICY_TYPE;
use crate::cmd::SESSION_POLICY_NAME_EXTRACTED;
use crate::cmd::iam_policy_claim_name_sa;
use s3lite_kernel::domain::kernel::arn;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::new_mapped_policy;
use crate::cmd::IAMSys;
use s3lite_types::reloc::api_errors::APIErrorCode;
use crate::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_NONE;
use anyhow::Error;
use crate::cmd::ReqHead;
use crate::cmd::TagCtx;
use crate::cmd::action_uses_object_version;
use crate::cmd::authorize_request_with_tags_with;
use crate::cmd::get_condition_values_with_tags;
use s3lite_types::reloc::api_errors::http_status;
use crate::cmd::policy_existing_object_tags_with;
use crate::cmd::to_api_error;
use std::collections::HashMap;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;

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

// What is needed to decide whether the request's action is explicitly denied to the caller.
pub struct ExplicitDenyCheck<'a, 'auth> {
    pub auth: &'a AuthCtx<'auth>,
    pub request_head: &'a ReqHead,
    pub action: policy::Action,
    pub tags: TagCtx<'a>,
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub region: String,
}

impl ExplicitDenyCheck<'_, '_> {
    pub fn condition_values(&self, location: &str, cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
        let mut values = get_condition_values_with_tags(self.auth.iam, self.request_head, location, cred, self.tags);
        if action_uses_object_version(self.action) {
            if self.version_id.is_empty() {
                values.remove("versionid");
            } else {
                values.insert("versionid".to_string(), vec![self.version_id.clone()]);
            }
        }
        values
    }

    // Does a Deny statement of the bucket policy match the anonymous request?
    pub async fn denied_for_anonymous(&self) -> bool {
        let Ok(bucket_policy) = self.auth.buckets.policy_sys.get_value(&self.bucket).await else {
            return false;
        };
        let args = policy::BucketPolicyArgs {
            action: self.action,
            bucket_name: self.bucket.clone(),
            object_name: self.object.clone(),
            condition_values: self.condition_values(&self.region, &auth::anonymous_credentials()),
            is_owner: false,
            ..Default::default()
        };
        bucket_policy.statements.iter().filter(|statement| statement.effect == policy::DENY).any(|statement| {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.is_allowed(&args)
        })
    }

    // Does a policy of the credential deny the action?
    pub async fn denied_for_credentials(&self, cred: &auth::Credentials) -> bool {
        let args = policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: self.action,
            bucket_name: self.bucket.clone(),
            object_name: self.object.clone(),
            condition_values: self.condition_values("", cred),
            is_owner: false,
            claims: cred.claims.clone(),
            deny_only: true,
            ..Default::default()
        };
        let iam_sys = &self.auth.iam.iam_sys;
        if self.auth.iam.authz_plugin().is_some() {
            return !iam_sys.is_allowed(args).await;
        }
        if !iam_sys.initialized() {
            return false;
        }
        for policies in iam_sys.policy_sets_for_explicit_deny(cred).await {
            if !policies.is_empty() && !policy::merge_all_policies(&policies).is_allowed(&args) {
                return true;
            }
        }
        false
    }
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

impl IAMSys {
    // The names of the policies that apply to the credential; none when they cannot be determined.
    pub async fn explicit_deny_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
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
