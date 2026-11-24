//! Vocabulary of the request auth context that the core and the crates below it share.
#![warn(unused_must_use)]
use base64::Engine;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::SESSION_POLICY_NAME_EXTRACTED;
use crate::cmd::auth_n_log_if;
use crate::internal::logger;
use s3lite_types::reloc::api_errors::ERR_ACCESS_KEY_DISABLED;
use s3lite_types::reloc::api_errors::ERR_IAM_NOT_INITIALIZED;
use s3lite_types::reloc::api_errors::ERR_INVALID_TOKEN;
use s3lite_types::reloc::api_errors::ERR_NO_ACCESS_KEY;
use std::collections::HashMap;
use crate::cmd::SITE_REPLICATOR_SVC_ACC;
use crate::cmd::get_token_signing_key;
use crate::cmd::to_api_error_code;
use crate::cmd::GLOBAL_SRV_DEFAULT_REGION;
use crate::cmd::AuthCtx;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::reloc::api_errors::ERR_NONE;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use s3lite_auth::jwt as xjwt;
use s3lite_policy::domain::policy;
use crate::cmd::IamState;
use subtle::ConstantTimeEq;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_types::reloc::api_errors::ERR_INVALID_ACCESS_KEY_ID;

pub const JWT_ALGORITHM: &str = "Bearer";

/// `iss` claim check of the metrics bearer token: the claim must be present and equal `want`.
pub fn issuer_is(claims: &serde_json::Map<String, serde_json::Value>, want: &str) -> bool {
    match claims.get("iss").and_then(|value| value.as_str()) {
        Some(iss) if !iss.is_empty() => subtle::ConstantTimeEq::ct_eq(iss.as_bytes(), want.as_bytes()).into(),
        _ => false,
    }
}

// newCachedAuthToken returns the cached token.
pub fn new_cached_auth_token(iam: &'static IamState) -> Box<dyn Fn() -> String + Send + Sync> {
    Box::new(|| iam.node_auth_token.read().clone())
}

/// Where the payload hash of the canonical request comes from.
#[derive(Clone, Copy)]
pub enum Payload<'a> {
    /// The value the client declared in `x-amz-content-sha256` (the header is required; a streaming one is refused).
    Declared,
    /// The body of the request, already read: the hash is its SHA-256.
    Body(&'a [u8]),
}

/// The scope a request must be signed for: the service of its credential scope and the region of the site (empty: any).
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub service: &'static str,
    pub region: &'a str,
}

/// A check that ends in an API error code.
pub type Verdict<T> = std::result::Result<T, s3lite_types::reloc::api_errors::APIErrorCode>;

/// The credentials of the access key `access_key` with the claims of the session token `token`, and whether the account is the
/// owner. The account must exist and be enabled, its token must be the one it needs, and root access must not be turned off.
pub async fn check_key_valid(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str, access_key: &str) -> (auth::Credentials, bool, APIErrorCode) {
    let mut cred = match account(auth, ctx, access_key).await {
        Ok(cred) => cred,
        Err(code) => return (auth::Credentials::default(), false, code),
    };
    let (claims, code) = check_claims_from_token(auth, ctx, token, &cred);
    if code != ERR_NONE {
        return (cred, false, code);
    }
    cred.claims = claims.clone().unwrap_or_default();
    match owner_of(auth, &cred, claims.as_ref()) {
        Ok(owner) => (cred, owner, ERR_NONE),
        Err(code) => (cred, false, code),
    }
}

/// Whether the region of a request is the one of the site. A site without region takes any, and the old clients that sign
/// for "US" mean the default region.
pub fn region_matches(request_region: &str, site_region: &str) -> bool {
    let alias = |region: &str| if region == "US" { GLOBAL_SRV_DEFAULT_REGION.to_string() } else { region.to_string() };
    site_region.is_empty() || alias(request_region) == alias(site_region)
}

/// The account of an access key: the root account or an IAM account (a disabled one is not usable).
pub async fn account(auth: &AuthCtx<'_>, ctx: &Ctx, access_key: &str) -> Verdict<auth::Credentials> {
    let root = auth.iam.active_cred.read().clone();
    if root.access_key == access_key {
        return Ok(root);
    }
    let iam = auth.iam.iam_sys.read().clone().filter(|iam| iam.initialized()).ok_or(ERR_IAM_NOT_INITIALIZED)?;
    // A server that is coming up answers 503 until its IAM is initialized, and clients retry.
    let (user, found) = iam.check_key(ctx, access_key).await.map_err(|_| ERR_IAM_NOT_INITIALIZED)?;
    match (found, user.credentials.status == auth::ACCOUNT_OFF) {
        (true, _) => Ok(user.credentials),
        (false, true) => Err(ERR_ACCESS_KEY_DISABLED),
        (false, false) => Err(ERR_INVALID_ACCESS_KEY_ID),
    }
}

/// The claims of the session token of a request for the account, checked against the rules of the token: the claims when the
/// token is the one the account needs (empty claims when it needs none), the API error code otherwise.
pub fn check_claims_from_token(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str, cred: &auth::Credentials) -> (Option<HashMap<String, serde_json::Value>>, APIErrorCode) {
    claims_from_token_with(auth, ctx, token, cred, &mut || token_secret(auth, cred))
}

/// `check_claims_from_token` with the key of the account given by `secret_of`, which is asked only once the token passed the rules.
pub(crate) fn claims_from_token_with(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str, cred: &auth::Credentials, secret_of: &mut dyn FnMut() -> Result<String>) -> (Option<HashMap<String, serde_json::Value>>, APIErrorCode) {
    if let Some(broken) = token_rule_broken(token, cred) {
        return (None, broken);
    }
    // Expired credentials must return error right away.
    if cred.is_temp() && cred.is_expired() {
        return (None, to_api_error_code(ctx, anyhow::Error::new(AuthTokenError::InvalidAccessKeyID)));
    }
    let secret = match secret_of() {
        Ok(secret) => secret,
        Err(err) => return (None, to_api_error_code(ctx, err)),
    };
    let token = if cred.is_service_account() { cred.session_token.as_str() } else { token };
    if token.is_empty() {
        return (Some(HashMap::new()), ERR_NONE);
    }
    match get_claims_from_token_with_secret_with(auth, token, &secret) {
        Ok(claims) => (Some(claims.map().into_iter().collect()), ERR_NONE),
        Err(err) => (None, to_api_error_code(ctx, err)),
    }
}

pub fn get_claims_from_token_with_secret_with(auth: &AuthCtx<'_>, token: &str, secret: &str) -> Result<xjwt::MapClaims> {
    // JWT token for x-amz-security-token is signed with admin
    // secret key, temporary credentials become invalid if
    // server admin credentials change. This is done to ensure
    // that clients cannot decode the token using the temp
    // secret keys and generate an entirely new claim by essentially
    // hijacking the policies. We need to make sure that this is
    // based on admin credential such that token cannot be decoded
    // on the client side and is treated like an opaque value.
    let mut claims = match auth::extract_claims(token, secret) {
        Ok(extracted) => extracted,
        Err(_err) => {
            use subtle::ConstantTimeEq;
            if secret.as_bytes().ct_eq(auth.iam.active_cred.read().secret_key.as_bytes()).unwrap_u8() == 1 {
                return Err(AuthTokenError::Authentication.into());
            }
            match auth::extract_claims(token, &auth.iam.active_cred.read().secret_key) {
                Ok(extracted) => extracted,
                Err(_err) => return Err(AuthTokenError::Authentication.into()),
            }
        }
    };

    // If AuthZPlugin is set, return without any further checks.
    if auth.iam.authz_plugin().is_some() {
        return Ok(claims);
    }

    // Check if a session policy is set. If so, decode it here.
    let (sp, spok) = claims.lookup(policy::SESSION_POLICY_NAME);
    if spok {
        // Looks like subpolicy is set and is a string, if set then its
        // base64 encoded, decode it. Decoding fails reject such
        // requests.
        let sp_bytes = match base64::engine::general_purpose::STANDARD.decode(sp) {
            Ok(bytes) => bytes,
            Err(err) => {
                // Base64 decoding fails, we should log to indicate
                // something is malforming the request sent by client.
                auth_n_log_if(&GLOBAL_CONTEXT, anyhow::Error::from(err), &[logger::ERROR_KIND]);
                return Err(AuthTokenError::Authentication.into());
            }
        };
        claims.map_claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(String::from_utf8_lossy(&sp_bytes).to_string()));
    }

    Ok(claims)
}

/// Whether the account is the owner: the root account or one of its (non-replicator) accounts, unless a session policy
/// narrows it. Root access may be turned off.
pub fn owner_of(auth: &AuthCtx<'_>, cred: &auth::Credentials, claims: Option<&HashMap<String, serde_json::Value>>) -> Verdict<bool> {
    let root = auth.iam.active_cred.read().access_key.clone();
    let owner = cred.access_key == root || (cred.parent_user == root && cred.access_key != SITE_REPLICATOR_SVC_ACC);
    if owner && !auth.host.api.snapshot().permit_root_access() {
        return Err(ERR_ACCESS_KEY_DISABLED);
    }
    Ok(owner && !claims.is_some_and(|c| c.contains_key(policy::SESSION_POLICY_NAME)))
}

/// The rule of the session token of an account that the token itself breaks, if any.
pub fn token_rule_broken(token: &str, cred: &auth::Credentials) -> Option<APIErrorCode> {
    let (temp, service) = (cred.is_temp(), cred.is_service_account());
    let same = bool::from(token.as_bytes().ct_eq(cred.session_token.as_bytes()));
    let rules = [
        // x-amz-security-token is not allowed for anonymous access
        (!token.is_empty() && cred.access_key.is_empty(), ERR_NO_ACCESS_KEY),
        // temporary credentials always carry their token, static credentials never do
        (token.is_empty() && temp && !service, ERR_INVALID_TOKEN),
        (!token.is_empty() && !temp, ERR_INVALID_TOKEN),
        // the token of a temporary account must be its own
        (!service && temp && !same, ERR_INVALID_TOKEN),
    ];
    rules.into_iter().find_map(|(broken, code)| broken.then_some(code))
}

/// The key that signed the token of an account: the root secret, or the signing key of the site replication for the accounts
/// it replicates. A service account signs its own token.
pub fn token_secret(auth: &AuthCtx<'_>, cred: &auth::Credentials) -> Result<String> {
    let root = auth.iam.active_cred.read().clone();
    token_secret_of(&root, auth.repl.site_replication_sys.is_enabled(), &mut || get_token_signing_key(auth), cred)
}

/// The key that signed the token of an account, given the root account, whether site replication is on and where its signing key is.
pub(crate) fn token_secret_of(root: &auth::Credentials, site_replication: bool, signing_key: &mut dyn FnMut() -> Result<String>, cred: &auth::Credentials) -> Result<String> {
    let mut secret = root.secret_key.clone();
    if site_replication && cred.access_key != SITE_REPLICATOR_SVC_ACC {
        let signing = signing_key()?;
        if cred.parent_user != root.access_key || cred.is_temp() {
            secret = signing;
        }
    }
    Ok(if cred.is_service_account() { cred.secret_key.clone() } else { secret })
}

#[cfg(test)]
#[path = "request_auth_types_tests.rs"]
mod request_auth_types_tests;
