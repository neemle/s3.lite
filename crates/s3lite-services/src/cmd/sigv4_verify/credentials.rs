//! The credentials behind an access key, as every authentication reads them: the account (root or IAM, temporary, service
//! account), the checks of its session token and claims, and whether it is the owner.
use super::super::*;
use super::Verdict;
use crate::internal::auth;
use crate::pkg::policy;
use crate::prelude::*;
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
    if code != ErrNone {
        return (cred, false, code);
    }
    cred.Claims = claims.clone().unwrap_or_default();
    match owner_of(auth, &cred, claims.as_ref()) {
        Ok(owner) => (cred, owner, ErrNone),
        Err(code) => (cred, false, code),
    }
}

/// The account of an access key: the root account or an IAM account (a disabled one is not usable).
async fn account(auth: &AuthCtx<'_>, ctx: &Ctx, access_key: &str) -> Verdict<auth::Credentials> {
    let root = auth.iam.active_cred.read().clone();
    if root.AccessKey == access_key {
        return Ok(root);
    }
    let iam = auth.iam.iam_sys.read().clone().filter(|iam| iam.Initialized()).ok_or(ErrIAMNotInitialized)?;
    // A server that is coming up answers 503 until its IAM is initialized, and clients retry.
    let (user, found) = iam.CheckKey(ctx, access_key).await.map_err(|_| ErrIAMNotInitialized)?;
    match (found, user.Credentials.Status == auth::AccountOff) {
        (true, _) => Ok(user.Credentials),
        (false, true) => Err(ErrAccessKeyDisabled),
        (false, false) => Err(ErrInvalidAccessKeyID),
    }
}

/// Whether the account is the owner: the root account or one of its (non-replicator) accounts, unless a session policy
/// narrows it. Root access may be turned off.
fn owner_of(auth: &AuthCtx<'_>, cred: &auth::Credentials, claims: Option<&HashMap<String, serde_json::Value>>) -> Verdict<bool> {
    let root = auth.iam.active_cred.read().AccessKey.clone();
    let owner = cred.AccessKey == root || (cred.ParentUser == root && cred.AccessKey != siteReplicatorSvcAcc);
    if owner && !auth.cfg.api_config.permitRootAccess() {
        return Err(ErrAccessKeyDisabled);
    }
    Ok(owner && !claims.is_some_and(|c| c.contains_key(policy::SessionPolicyName)))
}

/// The rule of the session token of an account that the token itself breaks, if any.
fn token_rule_broken(token: &str, cred: &auth::Credentials) -> Option<APIErrorCode> {
    let (temp, service) = (cred.IsTemp(), cred.IsServiceAccount());
    let same = bool::from(token.as_bytes().ct_eq(cred.SessionToken.as_bytes()));
    let rules = [
        // x-amz-security-token is not allowed for anonymous access
        (!token.is_empty() && cred.AccessKey.is_empty(), ErrNoAccessKey),
        // temporary credentials always carry their token, static credentials never do
        (token.is_empty() && temp && !service, ErrInvalidToken),
        (!token.is_empty() && !temp, ErrInvalidToken),
        // the token of a temporary account must be its own
        (!service && temp && !same, ErrInvalidToken),
    ];
    rules.into_iter().find_map(|(broken, code)| broken.then_some(code))
}

/// The key that signed the token of an account: the root secret, or the signing key of the site replication for the accounts
/// it replicates. A service account signs its own token.
fn token_secret(auth: &AuthCtx<'_>, cred: &auth::Credentials) -> Result<String> {
    let (root_key, mut secret) = {
        let root = auth.iam.active_cred.read();
        (root.AccessKey.clone(), root.SecretKey.clone())
    };
    if auth.repl.site_replication_sys.isEnabled() && cred.AccessKey != siteReplicatorSvcAcc {
        let signing = getTokenSigningKey(auth)?;
        if cred.ParentUser != root_key || cred.IsTemp() {
            secret = signing;
        }
    }
    Ok(if cred.IsServiceAccount() { cred.SecretKey.clone() } else { secret })
}

/// The claims of the session token of a request for the account, checked against the rules of the token: the claims when the
/// token is the one the account needs (empty claims when it needs none), the API error code otherwise.
pub fn check_claims_from_token(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str, cred: &auth::Credentials) -> (Option<HashMap<String, serde_json::Value>>, APIErrorCode) {
    if let Some(broken) = token_rule_broken(token, cred) {
        return (None, broken);
    }
    // Expired credentials must return error right away.
    if cred.IsTemp() && cred.IsExpired() {
        return (None, toAPIErrorCode(ctx, anyhow::Error::new(AuthTokenError::InvalidAccessKeyID)));
    }
    let secret = match token_secret(auth, cred) {
        Ok(secret) => secret,
        Err(err) => return (None, toAPIErrorCode(ctx, err)),
    };
    let token = if cred.IsServiceAccount() { cred.SessionToken.as_str() } else { token };
    if token.is_empty() {
        return (Some(HashMap::new()), ErrNone);
    }
    match getClaimsFromTokenWithSecretWith(auth, token, &secret) {
        Ok(claims) => (Some(claims.Map().into_iter().collect()), ErrNone),
        Err(err) => (None, toAPIErrorCode(ctx, err)),
    }
}
