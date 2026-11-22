//! The credentials behind an access key, as every authentication reads them: the account (root or IAM, temporary, service
//! account), the checks of its session token and claims, and whether it is the owner.
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::reloc::api_errors::ERR_ACCESS_KEY_DISABLED;
use s3lite_types::reloc::api_errors::ERR_IAM_NOT_INITIALIZED;
use s3lite_types::reloc::api_errors::ERR_INVALID_ACCESS_KEY_ID;
use s3lite_types::reloc::api_errors::ERR_INVALID_TOKEN;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::api_errors::ERR_NO_ACCESS_KEY;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_service_core::cmd::SITE_REPLICATOR_SVC_ACC;
use s3lite_service_core::cmd::get_claims_from_token_with_secret_with;
use s3lite_api_vocabulary::get_token_signing_key;
use s3lite_service_core::cmd::to_api_error_code;
use super::Verdict;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use subtle::ConstantTimeEq;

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

/// The account of an access key: the root account or an IAM account (a disabled one is not usable).
async fn account(auth: &AuthCtx<'_>, ctx: &Ctx, access_key: &str) -> Verdict<auth::Credentials> {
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

/// Whether the account is the owner: the root account or one of its (non-replicator) accounts, unless a session policy
/// narrows it. Root access may be turned off.
fn owner_of(auth: &AuthCtx<'_>, cred: &auth::Credentials, claims: Option<&HashMap<String, serde_json::Value>>) -> Verdict<bool> {
    let root = auth.iam.active_cred.read().access_key.clone();
    let owner = cred.access_key == root || (cred.parent_user == root && cred.access_key != SITE_REPLICATOR_SVC_ACC);
    if owner && !auth.cfg.api_config.permit_root_access() {
        return Err(ERR_ACCESS_KEY_DISABLED);
    }
    Ok(owner && !claims.is_some_and(|c| c.contains_key(policy::SESSION_POLICY_NAME)))
}

/// The rule of the session token of an account that the token itself breaks, if any.
fn token_rule_broken(token: &str, cred: &auth::Credentials) -> Option<APIErrorCode> {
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
fn token_secret(auth: &AuthCtx<'_>, cred: &auth::Credentials) -> Result<String> {
    let (root_key, mut secret) = {
        let root = auth.iam.active_cred.read();
        (root.access_key.clone(), root.secret_key.clone())
    };
    if auth.repl.site_replication_sys.is_enabled() && cred.access_key != SITE_REPLICATOR_SVC_ACC {
        let signing = get_token_signing_key(auth)?;
        if cred.parent_user != root_key || cred.is_temp() {
            secret = signing;
        }
    }
    Ok(if cred.is_service_account() { cred.secret_key.clone() } else { secret })
}

/// The claims of the session token of a request for the account, checked against the rules of the token: the claims when the
/// token is the one the account needs (empty claims when it needs none), the API error code otherwise.
pub fn check_claims_from_token(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str, cred: &auth::Credentials) -> (Option<HashMap<String, serde_json::Value>>, APIErrorCode) {
    if let Some(broken) = token_rule_broken(token, cred) {
        return (None, broken);
    }
    // Expired credentials must return error right away.
    if cred.is_temp() && cred.is_expired() {
        return (None, to_api_error_code(ctx, anyhow::Error::new(AuthTokenError::InvalidAccessKeyID)));
    }
    let secret = match token_secret(auth, cred) {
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
