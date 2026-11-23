//! What the IAM store layer and the config code of the core need from the IAM service and what is pure enough not to
//! belong to it: policy-type constants, the key prefixes of the stored IAM items, the session-policy checks and the
//! marshalling of the embedded service-account policy. (The IAM service itself is the crate `s3lite-iam`.)
#![warn(unused_must_use)]
use anyhow::Result;
use crate::cmd::hub_ports::{PoolDecommissionControl, RemoteTargetAdministration, ReplicationStatsUpdates};
use crate::cmd::iam_types::extract_jwt_claims;
use crate::cmd::logging::iam_log_if;
use crate::cmd::lowered::AuthCtx;
use crate::cmd::utils::iam_policy_claim_name_sa;
use s3lite_auth::auth;
use s3lite_bucket_types::bucket_meta_ports::{BucketConfigUpdates, BucketPolicyQueries};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::credentials;
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::iam::UserIdentity;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::pkg::policy;
use std::sync::LazyLock;
use crate::s3_client::pkg::set;
use crate::internal::jwt;

pub const EMBEDDED_POLICY_TYPE: &str = "embedded-policy";

pub const INHERITED_POLICY_TYPE: &str = "inherited-policy";

pub const MAX_SVC_SESSION_POLICY_SIZE: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct CleanEntitiesQuery {
    pub users: HashMap<String, Option<set::StringSet>>,
    pub groups: set::StringSet,
    pub policies: set::StringSet,
}

pub fn svc_acct_claims_have_embedded_policy(claims: &serde_json::Map<String, serde_json::Value>) -> bool {
    let policy_type = claims.get(&iam_policy_claim_name_sa()).and_then(|value| value.as_str()).unwrap_or("");
    policy_type == EMBEDDED_POLICY_TYPE
}

// marshalServiceAccountPolicy validates a supplied policy and normalizes its
// version without changing the caller's policy. An empty policy means inheritance.
pub fn marshal_service_account_policy(session_policy: Option<&policy::Policy>) -> Result<Option<Vec<u8>>> {
    let Some(session_policy) = session_policy else { return Ok(None) };
    let mut normalized = session_policy.clone();
    if normalized.version.is_empty() {
        normalized.version = policy::DEFAULT_VERSION.to_string();
    }
    normalized.ensure_valid()?;
    if normalized.is_blank() {
        return Ok(None);
    }
    let buffer = serde_json::to_vec(&normalized)?;
    if buffer.len() > MAX_SVC_SESSION_POLICY_SIZE {
        return Err(IamError::SessionPolicyTooLarge.into());
    }
    Ok(Some(buffer))
}

// serviceAccountSnapshot returns the service account `identity`, a record loaded from
// storage, as the create that replication, the first sync, heal and export
// carry. Its claims and its embedded policy are read from the token of that
// record, so that every part of the snapshot is of one revision: a server's
// cache may hold the account as it was before an edit made through another
// server.
pub fn service_account_snapshot(auth: &AuthCtx, identity: UserIdentity) -> Result<admin_types::SRSvcAccCreate> {
    let mut jwt_claims = extract_jwt_claims(auth, &identity)?;
    // Extraction adds a decoded policy for local authorization. Transport only
    // the token's claims, so peers and imports do not sign this derived value.
    jwt_claims.delete(SESSION_POLICY_NAME_EXTRACTED.as_str());
    let embedded_policy = embedded_service_account_policy(&jwt_claims)?;
    let mut policy_json: Vec<u8> = Vec::new();
    if let Some(embedded_policy) = &embedded_policy {
        policy_json = serde_json::to_vec(embedded_policy)?;
    }
    let credentials = identity.credentials;
    Ok(admin_types::SRSvcAccCreate {
        parent: credentials.parent_user.clone(),
        access_key: credentials.access_key.clone(),
        secret_key: credentials.secret_key.clone(),
        groups: credentials.groups.clone(),
        claims: jwt_claims.map().into_iter().collect(),
        session_policy: policy_json,
        status: credentials.status.clone(),
        name: credentials.name.clone(),
        description: credentials.description.clone(),
        expiration: Some(credentials.expiration),
        ..Default::default()
    })
}

pub static SESSION_POLICY_NAME_EXTRACTED: LazyLock<String> = LazyLock::new(|| format!("{}{}", policy::SESSION_POLICY_NAME, "-extracted"));

// (has a session policy, the session policy allows the request)
pub fn is_allowed_by_session_policy_for_service_account(args: &policy::Args) -> (bool, bool) {
    match session_policy_claim(args) {
        SessionPolicyClaim::Absent => (false, false),
        SessionPolicyClaim::Unusable => (true, false),
        // SPECIAL CASE: For service accounts, any valid JSON is allowed as a
        // policy, regardless of whether the number of statements is 0, this
        // includes `null`, `{}` and `{"Statement": null}`. In fact, s3.lite Console
        // sends `null` when no policy is set and the intended behavior is that the
        // service account should inherit parent policy. So when policy is empty in
        // all fields we return hasSessionPolicy=false.
        SessionPolicyClaim::Parsed(sub_policy) if sub_policy.version.is_empty() && sub_policy.statements.is_empty() && sub_policy.id.is_empty() => (false, false),
        SessionPolicyClaim::Parsed(sub_policy) => (true, session_policy_allows(args, &sub_policy)),
    }
}

// (has a session policy, the session policy allows the request)
pub fn is_allowed_by_session_policy(args: &policy::Args) -> (bool, bool) {
    match session_policy_claim(args) {
        SessionPolicyClaim::Absent => (false, false),
        SessionPolicyClaim::Unusable => (true, false),
        // Policy without Version string value reject it.
        SessionPolicyClaim::Parsed(sub_policy) if sub_policy.version.is_empty() => (true, false),
        SessionPolicyClaim::Parsed(sub_policy) => (true, session_policy_allows(args, &sub_policy)),
    }
}

// embeddedServiceAccountPolicy returns the policy embedded in the token of a
// service account, or nil when the account has the policies of its parent.
pub fn embedded_service_account_policy(jwt_claims: &jwt::MapClaims) -> Result<Option<policy::Policy>> {
    use base64::Engine;
    let (policy_type, has_policy_type) = jwt_claims.lookup(&iam_policy_claim_name_sa());
    let (session_policy, has_session_policy) = jwt_claims.lookup(policy::SESSION_POLICY_NAME);
    if !has_policy_type || !has_session_policy || policy_type != EMBEDDED_POLICY_TYPE {
        return Ok(None);
    }
    let policy_bytes = base64::engine::general_purpose::STANDARD.decode(&session_policy)?;
    Ok(Some(policy::parse_config(&mut std::io::Cursor::new(policy_bytes))?))
}

// What the extracted session policy claim of a request holds.
pub enum SessionPolicyClaim {
    Absent,
    // Present but not a string or not a parseable policy: the request is rejected.
    Unusable,
    Parsed(policy::Policy),
}

pub fn session_policy_claim(args: &policy::Args) -> SessionPolicyClaim {
    // Now check if we have a sessionPolicy.
    let Some(claim) = args.claims.get(&*SESSION_POLICY_NAME_EXTRACTED) else {
        return SessionPolicyClaim::Absent;
    };

    let Some(policy_text) = claim.as_str() else {
        // Sub policy if set, should be a string reject
        // malformed/malicious requests.
        return SessionPolicyClaim::Unusable;
    };

    // Check if policy is parseable.
    match policy::parse_config(&mut std::io::Cursor::new(policy_text.as_bytes().to_vec())) {
        Ok(parsed) => SessionPolicyClaim::Parsed(parsed),
        Err(error) => {
            // Log any error in input session policy config.
            iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
            SessionPolicyClaim::Unusable
        }
    }
}

// Whether a valid session policy allows the request.
//
// As the session policy exists, even if the parent is the root account, it
// must be restricted by it. So, we set `.IsOwner` to false here
// unconditionally.
//
// We also set `DenyOnly` arg to false here - this is an IMPORTANT corner
// case: DenyOnly is used only for allowing an account to do actions related
// to its own account (like create service accounts for itself, among
// others). However when a session policy is present, we need to validate
// that the action is actually allowed, rather than checking if the action
// is only disallowed.
pub fn session_policy_allows(args: &policy::Args, sub_policy: &policy::Policy) -> bool {
    let mut session_policy_args = args.clone();
    session_policy_args.is_owner = false;
    session_policy_args.deny_only = false;
    sub_policy.is_allowed(&session_policy_args)
}
