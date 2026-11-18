//! PORT OF go-src/cmd/jwt.go (139 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;
use crate::prelude::*;


use crate::internal::auth;
use crate::internal::jwt as xjwt;
use crate::pkg::policy;

pub(crate) const JWT_ALGORITHM: &str = "Bearer";


// Inter-node JWT token expiry is 100 years approx.
pub(crate) const DEFAULT_INTER_NODE_JWT_EXPIRY: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);

pub fn authenticate_node(access_key: &str, secret_key: &str) -> Result<String> {
    let mut claims = xjwt::new_standard_claims();
    claims.set_expiry(std::time::SystemTime::now() + DEFAULT_INTER_NODE_JWT_EXPIRY);
    claims.set_access_key(access_key);

    // Go: jwtgo.NewWithClaims(jwtgo.SigningMethodHS512, claims).SignedString(secret). Peers verify the claims and the
    // signature only, so the header member order of the JWT crate is as good as Go's.
    let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512);
    Ok(jsonwebtoken::encode(&header, &*claims, &jsonwebtoken::EncodingKey::from_secret(secret_key.as_bytes()))?)
}

/// The bearer token of the Authorization header: the value without a leading "Bearer " (any case), `None` when the
/// header is absent or empty.
pub(crate) fn authorization_token(request: &ReqHead) -> Option<String> {
    bearer_token(&xhttp::hdr::get(&request.headers, "Authorization"))
}

/// The bearer token of an Authorization header value: the value without a leading "Bearer " (any case), `None` when
/// it is empty.
pub fn bearer_token(value: &str) -> Option<String> {
    let value = value.to_string();
    if value.is_empty() {
        return None;
    }
    let bearer = value.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "));
    Some(if bearer { value[7..].to_string() } else { value })
}

/// `iss` claim check of the metrics bearer token: the claim must be present and equal `want`.
pub(crate) fn issuer_is(claims: &serde_json::Map<String, serde_json::Value>, want: &str) -> bool {
    match claims.get("iss").and_then(|v| v.as_str()) {
        Some(iss) if !iss.is_empty() => subtle::ConstantTimeEq::ct_eq(iss.as_bytes(), want.as_bytes()).into(),
        _ => false,
    }
}

// metricsSigningKey - the secret a metrics bearer token has to be signed with: the root secret for the root access key,
// else the (enabled, unexpired) credentials of the user the token names. A token that does not parse gets an error
// here and the parser rejects it (the answer is AuthTokenError::Authentication either way).
async fn metrics_signing_key_with(auth: &AuthCtx<'_>, ctx: &Ctx, token: &str) -> Result<Vec<u8>> {
    let mut peek = xjwt::new_map_claims();
    let mut buffer = vec![0u8; xjwt::BASE64_BUFFER_SIZE];
    xjwt::parse_unverified_map_claims(token.as_bytes(), &mut peek, &mut buffer)?;
    let (mut access_key, ok) = peek.lookup("accessKey");
    if !ok {
        access_key = peek.lookup("sub").0;
    }
    if access_key == auth.iam.active_cred.read().access_key {
        if !auth.cfg.api_config.permit_root_access() {
            // if root access is disabled, fail this request.
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }
        return Ok(auth.iam.active_cred.read().secret_key.clone().into_bytes());
    }
    let (u, ok) = auth.iam.iam_sys.get_user(ctx, &access_key).await;
    if !ok {
        // Credentials will be invalid but for disabled return a different error in such a scenario.
        return Err(if u.credentials.status == auth::ACCOUNT_OFF { AuthTokenError::AccessKeyDisabled.into() } else { AuthTokenError::InvalidAccessKeyID.into() });
    }
    let cred = u.credentials;
    if cred.is_temp() && cred.is_expired() {
        return Err(AuthTokenError::InvalidAccessKeyID.into()); // expired credentials
    }
    Ok(cred.secret_key.into_bytes())
}


// Check if the request is authenticated.
// Returns nil if the request is authenticated. AuthTokenError::NoAuthToken if token missing.
// Returns AuthTokenError::Authentication for all other errors.
pub(crate) async fn metrics_request_authenticate_with(auth: &AuthCtx<'_>, ctx: &Ctx, request: &ReqHead) -> Result<(Option<xjwt::MapClaims>, Vec<String>, bool)> {
    let Some(token) = authorization_token(request) else {
        return Err(AuthTokenError::NoAuthToken.into());
    };
    let mut claims = xjwt::new_map_claims();
    // The parser's key lookup is a sync callback: the (async) lookup runs first, from the token's unverified access
    // key, and the callback hands its result over. The signature is still checked with that key.
    let looked_up = parking_lot::Mutex::new(Some(metrics_signing_key_with(auth, ctx, &token).await));
    if let Err(_err) = xjwt::parse_with_claims(&token, &mut claims, Some(&|_claims: &xjwt::MapClaims| -> Result<Vec<u8>> {
        looked_up.lock().take().unwrap_or_else(|| Err(AuthTokenError::Authentication.into()))
    })) {
        return Err(AuthTokenError::Authentication.into());
    }
    let mut owner = true;
    let mut groups: Vec<String> = Vec::new();
    if auth.iam.active_cred.read().access_key != claims.access_key {
        // Check if the access key is part of users credentials.
        let (u, ok) = auth.iam.iam_sys.get_user(ctx, &claims.access_key).await;
        if !ok {
            return Err(AuthTokenError::InvalidAccessKeyID.into());
        }
        let ucred = u.credentials;
        // get embedded claims
        let (eclaims, s3_err) = sigv4_verify::check_claims_from_token(auth, ctx, &get_session_token(request), &ucred);
        if s3_err != ERR_NONE {
            return Err(AuthTokenError::Authentication.into());
        }

        // maps.Copy(claims.MapClaims, eclaims)
        for (k, v) in eclaims.clone().unwrap_or_default() {
            claims.map_claims.insert(k, v);
        }

        // if root access is disabled, disable all its service accounts and temporary credentials.
        if ucred.parent_user == auth.iam.active_cred.read().access_key && !auth.cfg.api_config.permit_root_access() {
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }

        // Now check if we have a sessionPolicy.
        if eclaims.as_ref().is_some_and(|m| m.contains_key(policy::SESSION_POLICY_NAME)) {
            owner = false;
        } else {
            owner = auth.iam.active_cred.read().access_key == ucred.parent_user;
        }

        groups = ucred.groups;
    }

    Ok((Some(*claims), groups, owner))
}


// newCachedAuthToken returns the cached token.
pub fn new_cached_auth_token(iam: &'static IamState) -> Box<dyn Fn() -> String + Send + Sync> {
    Box::new(|| iam.node_auth_token.read().clone())
}

// AuthTokenError lives in s3lite-rpc-proto (its texts are inter-node wire vocabulary).
pub use s3lite_rpc_proto::cmd::auth_token_error::*;
