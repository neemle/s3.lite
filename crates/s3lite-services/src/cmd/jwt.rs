//! PORT OF go-src/cmd/jwt.go (139 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::auth;
use crate::internal::jwt as xjwt;
use crate::pkg::policy;
use crate::vendor::net_http as http;

pub const jwtAlgorithm: &str = "Bearer";

// Default JWT token for web handlers is one day.
pub const defaultJWTExpiry: Duration = Duration::from_secs(24 * 60 * 60);

// Inter-node JWT token expiry is 100 years approx.
pub const defaultInterNodeJWTExpiry: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);

pub fn authenticateNode(accessKey: &str, secretKey: &str) -> Result<String> {
    let mut claims = xjwt::NewStandardClaims();
    claims.SetExpiry(std::time::SystemTime::now() + defaultInterNodeJWTExpiry);
    claims.SetAccessKey(accessKey);

    // Go: jwtgo.NewWithClaims(jwtgo.SigningMethodHS512, claims).SignedString(secret). Peers verify the claims and the
    // signature only, so the header member order of the JWT crate is as good as Go's.
    let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512);
    Ok(jsonwebtoken::encode(&header, &*claims, &jsonwebtoken::EncodingKey::from_secret(secretKey.as_bytes()))?)
}

/// The bearer token of the Authorization header: the value without a leading "Bearer " (any case), `None` when the
/// header is absent or empty.
pub fn authorization_token(req: &http::Request) -> Option<String> {
    bearer_token(&req.Header.Get("Authorization"))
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
pub fn issuer_is(claims: &serde_json::Map<String, serde_json::Value>, want: &str) -> bool {
    match claims.get("iss").and_then(|v| v.as_str()) {
        Some(iss) if !iss.is_empty() => subtle::ConstantTimeEq::ct_eq(iss.as_bytes(), want.as_bytes()).into(),
        _ => false,
    }
}

// metricsSigningKey - the secret a metrics bearer token has to be signed with: the root secret for the root access key,
// else the (enabled, unexpired) credentials of the user the token names. A token that does not parse gets an error
// here and the parser rejects it (the answer is AuthTokenError::Authentication either way).
async fn metricsSigningKeyWith(auth: &AuthCtx<'_>, token: &str, req: &http::Request) -> Result<Vec<u8>> {
    let mut peek = xjwt::NewMapClaims();
    let mut buf = vec![0u8; xjwt::base64BufferSize];
    xjwt::ParseUnverifiedMapClaims(token.as_bytes(), &mut peek, &mut buf)?;
    let (mut accessKey, ok) = peek.Lookup("accessKey");
    if !ok {
        accessKey = peek.Lookup("sub").0;
    }
    if accessKey == auth.iam.active_cred.read().AccessKey {
        if !auth.cfg.api_config.permitRootAccess() {
            // if root access is disabled, fail this request.
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }
        return Ok(auth.iam.active_cred.read().SecretKey.clone().into_bytes());
    }
    let (u, ok) = auth.iam.iam_sys.GetUser(&req.Context(), &accessKey).await;
    if !ok {
        // Credentials will be invalid but for disabled return a different error in such a scenario.
        return Err(if u.Credentials.Status == auth::AccountOff { AuthTokenError::AccessKeyDisabled.into() } else { AuthTokenError::InvalidAccessKeyID.into() });
    }
    let cred = u.Credentials;
    if cred.IsTemp() && cred.IsExpired() {
        return Err(AuthTokenError::InvalidAccessKeyID.into()); // expired credentials
    }
    Ok(cred.SecretKey.into_bytes())
}

async fn metricsSigningKey(token: &str, req: &http::Request) -> Result<Vec<u8>> {
    metricsSigningKeyWith(&AuthCtx::global(), token, req).await
}

// Check if the request is authenticated.
// Returns nil if the request is authenticated. AuthTokenError::NoAuthToken if token missing.
// Returns AuthTokenError::Authentication for all other errors.
pub async fn metricsRequestAuthenticateWith(auth: &AuthCtx<'_>, req: &http::Request) -> Result<(Option<xjwt::MapClaims>, Vec<String>, bool)> {
    let token = match authorization_token(req) {
        Some(token) => token,
        None => return Err(AuthTokenError::NoAuthToken.into()),
    };
    let mut claims = xjwt::NewMapClaims();
    // The parser's key lookup is a sync callback: the (async) lookup runs first, from the token's unverified access
    // key, and the callback hands its result over. The signature is still checked with that key.
    let lookedUp = parking_lot::Mutex::new(Some(metricsSigningKeyWith(auth, &token, req).await));
    if let Err(err) = xjwt::ParseWithClaims(&token, &mut claims, Some(&|_claims: &xjwt::MapClaims| -> Result<Vec<u8>> {
        lookedUp.lock().take().unwrap_or_else(|| Err(AuthTokenError::Authentication.into()))
    })) {
        return Err(AuthTokenError::Authentication.into());
    }
    let mut owner = true;
    let mut groups: Vec<String> = Vec::new();
    if auth.iam.active_cred.read().AccessKey != claims.AccessKey {
        // Check if the access key is part of users credentials.
        let (u, ok) = auth.iam.iam_sys.GetUser(&req.Context(), &claims.AccessKey).await;
        if !ok {
            return Err(AuthTokenError::InvalidAccessKeyID.into());
        }
        let ucred = u.Credentials;
        // get embedded claims
        let (eclaims, s3Err) = checkClaimsFromTokenWith(auth, req, &ucred);
        if s3Err != ErrNone {
            return Err(AuthTokenError::Authentication.into());
        }

        // maps.Copy(claims.MapClaims, eclaims)
        for (k, v) in eclaims.clone().unwrap_or_default() {
            claims.MapClaims.insert(k, v);
        }

        // if root access is disabled, disable all its service accounts and temporary credentials.
        if ucred.ParentUser == auth.iam.active_cred.read().AccessKey && !auth.cfg.api_config.permitRootAccess() {
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }

        // Now check if we have a sessionPolicy.
        if eclaims.as_ref().is_some_and(|m| m.contains_key(policy::SessionPolicyName)) {
            owner = false;
        } else {
            owner = auth.iam.active_cred.read().AccessKey == ucred.ParentUser;
        }

        groups = ucred.Groups.clone();
    }

    Ok((Some(*claims), groups, owner))
}

pub async fn metricsRequestAuthenticate(req: &http::Request) -> Result<(Option<xjwt::MapClaims>, Vec<String>, bool)> {
    metricsRequestAuthenticateWith(&AuthCtx::global(), req).await
}

// newCachedAuthToken returns the cached token.
pub fn newCachedAuthToken() -> Box<dyn Fn() -> String + Send + Sync> {
    Box::new(|| app().iam.node_auth_token.read().clone())
}

// AuthTokenError lives in s3lite-rpc-proto (its texts are inter-node wire vocabulary).
pub use s3lite_rpc_proto::cmd::auth_token_error::*;
