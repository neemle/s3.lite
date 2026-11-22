use s3lite_types::reloc::api_errors::APIErrorCode;
use std::sync::Arc;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_service_core::cmd::Error;
use s3lite_types::reloc::iam::GroupInfo;
use s3lite_service_core::cmd::IAMStoreSys;
use s3lite_service_core::cmd::IAMSys;
use s3lite_types::domain::types::IamError;
use s3lite_ports::cmd::IamMappingLoader;
use s3lite_types::reloc::iam::MappedPolicyMap;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::TagCtx;
use s3lite_types::reloc::iam::UsersSysType;
use s3lite_service_core::cmd::authorize_request_with;
use s3lite_service_core::cmd::authorize_request_with_existing_tags_with;
use s3lite_service_core::cmd::authorize_versioned_request_with_existing_tags;
use s3lite_types::reloc::api_errors::http_status;
use s3lite_service_core::cmd::is_action_explicitly_denied_with;
use s3lite_types::reloc::iam::new_mapped_policy;
use s3lite_service_core::cmd::object_version_action;
use s3lite_service_core::cmd::policy_existing_object_tags_with;
use crate::session_policy_of;
use crate::sigv4_verify;
use s3lite_service_core::cmd::to_api_error;
use std::collections::HashMap;
use s3lite_s3client::pkg::set;
use s3lite_s3client::pkg::tags;
use s3lite_kernel::domain::kernel::arn;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_policy::domain::policy::condition;
use s3lite_ctx::Ctx;

pub async fn can_return_object_tags_header(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, version_id: &str, existing_tags: &str) -> bool {
    let req_info = logger::request_info(ctx);
    let prev_vid = req_info.version_id.get();
    req_info.set_version_id(version_id.to_string());
    scopeguard::defer! { req_info.set_version_id(prev_vid); }

    if is_action_explicitly_denied_with(auth, ctx, request_head, policy::GET_OBJECT_TAGGING_ACTION, TagCtx { existing: existing_tags, request: None }).await {
        return false;
    }
    let (ver_action, ok) = object_version_action(policy::GET_OBJECT_TAGGING_ACTION, version_id);
    if ok
        && is_action_explicitly_denied_with(auth, ctx, request_head, ver_action, TagCtx { existing: existing_tags, request: None }).await {
            return false;
        }
    if authorize_versioned_request_with_existing_tags(auth, ctx, request_head, (policy::GET_OBJECT_TAGGING_ACTION, version_id), existing_tags).await == ERR_NONE {
        return true;
    }
    !req_info.cred.read().access_key.is_empty() &&
        sigv4_verify::signed_header_names(request_head).is_some() &&
        authorize_request_with_existing_tags_with(auth, ctx, request_head, policy::REPLICATE_TAGS_ACTION, existing_tags).await == ERR_NONE
}

// authorizeRequestWithUnreadTags decides whether to disclose readErr for an
// object whose stored tags could not be read. It must not grant object access.
//
// Without the tags, an Allow statement that tests s3:ExistingObjectTag cannot
// match, so a caller allowed only by such a statement would get AccessDenied,
// which clients do not retry, for a transient server error such as lost read
// quorum. For a server error, try a bounded set of tags from the caller's
// policies and return the storage error if normal authorization accepts one.
// If no candidate passes, keep AccessDenied. This is not an exhaustive policy
// solver. For any other error, NoSuchKey among them, the tags stay empty.
pub async fn authorize_request_with_unread_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, read_err: impl std::borrow::Borrow<Error>) -> APIErrorCode {
    
    let s3_err = authorize_request_with(auth, ctx, request_head, action).await;
    if s3_err == ERR_NONE || to_api_error(ctx, read_err).http_status_code < http_status(::http::StatusCode::INTERNAL_SERVER_ERROR) {
        return s3_err;
    }
    authorize_request_with_tag_candidates(auth, ctx, request_head, action, s3_err).await
}

pub async fn authorize_request_with_tag_candidates(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, s3_err: APIErrorCode) -> APIErrorCode {
    for existing_tags in policy_existing_object_tags_with(auth, ctx, request_head, action).await.iter() {
        if authorize_request_with_existing_tags_with(auth, ctx, request_head, action, existing_tags).await == ERR_NONE {
            return ERR_NONE;
        }
    }
    s3_err
}





// unreadTagMappings reuses the normal user/group mapping lookup without lazy
// storage reads. Missing cache entries contribute no candidates; the regular
// authorization still decides whether any candidate is allowed.
pub struct UnreadTagMappings {
    pub iam_store_sys: Arc<IAMStoreSys>,
}

impl std::ops::Deref for UnreadTagMappings {
    type Target = IAMStoreSys;
    fn deref(&self) -> &IAMStoreSys {
        &self.iam_store_sys
    }
}

#[async_trait::async_trait]
impl IamMappingLoader for UnreadTagMappings {
    fn get_users_sys_type(&self) -> UsersSysType {
        self.iam_store_sys.iam_storage_api.get_users_sys_type()
    }

    async fn load_mapped_policy(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _mapping: &MappedPolicyMap) -> Result<()> {
        Err(IamError::NoSuchPolicy.into())
    }

    async fn load_group(&self, _ctx: &Ctx, _name: &str, _m: &mut HashMap<String, GroupInfo>) -> Result<()> {
        Err(IamError::NoSuchGroup.into())
    }
}

impl IAMSys {
    // The names of the policies of the credential in the cache; none when the cache cannot say.
    async fn unread_tag_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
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
        let loader = UnreadTagMappings { iam_store_sys: store.clone() };
        let (mut names, _) = cache.policy_db_get(&loader, name, false, false).await.ok()?;
        let groups = cache.policy_db_get_groups(&loader, !names.is_empty(), &cred.groups).await.ok()?;
        names.extend(groups);
        if derived && names.is_empty() {
            let (claims, _) = policy::get_policies_from_claims(&cred.claims, &self.iam_policy_claim_name_open_id());
            names = claims.to_slice();
        }
        Some(names)
    }

    // unreadTagPolicySets selects only this credential's cached policies. Base
    // and session policies remain separate because both must allow the request.
    // This only supplies candidates, so identity, claims and policy validity are
    // left to the normal authorization on each candidate.
    pub async fn unread_tag_policy_sets(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.unread_tag_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        let store = self.store();
        let cache = store.rlock();
        for name in names.iter() {
            if let Some(doc) = cache.iam_policy_docs_map.get(name) {
                sets[0].push(doc.policy.clone());
            }
        }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
    }
}








