//! PORT OF go-src/cmd/jwt.go (139 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use crate::internal::auth;
use crate::internal::jwt as xjwt;
use crate::pkg::policy;
use crate::vendor::jwtgo; // github.com/golang-jwt/jwt/v4
use crate::vendor::jwtreq; // github.com/golang-jwt/jwt/v4/request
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

    let jwt = jwtgo::NewWithClaims(&*jwtgo::SigningMethodHS512, &*claims);
    jwt.SignedString(secretKey.as_bytes())
}

// metricsSigningKey - the secret a metrics bearer token has to be signed with: the root secret for the root access key,
// else the (enabled, unexpired) credentials of the user the token names. A token that does not parse gets an error
// here and the parser rejects it (the answer is AuthTokenError::Authentication either way).
async fn metricsSigningKey(token: &str, req: &http::Request) -> Result<Vec<u8>> {
    let mut peek = xjwt::NewMapClaims();
    let mut buf = vec![0u8; xjwt::base64BufferSize];
    xjwt::ParseUnverifiedMapClaims(token.as_bytes(), &mut peek, &mut buf)?;
    let (mut accessKey, ok) = peek.Lookup("accessKey");
    if !ok {
        accessKey = peek.Lookup("sub").0;
    }
    if accessKey == globalActiveCred.read().AccessKey {
        if !globalAPIConfig.permitRootAccess() {
            // if root access is disabled, fail this request.
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }
        return Ok(globalActiveCred.read().SecretKey.clone().into_bytes());
    }
    let (u, ok) = globalIAMSys.GetUser(&req.Context(), &accessKey).await;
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

// Check if the request is authenticated.
// Returns nil if the request is authenticated. AuthTokenError::NoAuthToken if token missing.
// Returns AuthTokenError::Authentication for all other errors.
pub async fn metricsRequestAuthenticate(req: &http::Request) -> Result<(Option<xjwt::MapClaims>, Vec<String>, bool)> {
    let token = match jwtreq::AuthorizationHeaderExtractor.ExtractToken(req) {
        Ok(token) => token,
        Err(err) => {
            if jwtreq::is_ErrNoTokenInRequest(&err) {
                return Err(AuthTokenError::NoAuthToken.into());
            }
            return Err(err);
        }
    };
    let mut claims = xjwt::NewMapClaims();
    // The parser's key lookup is a sync callback: the (async) lookup runs first, from the token's unverified access
    // key, and the callback hands its result over. The signature is still checked with that key.
    let lookedUp = parking_lot::Mutex::new(Some(metricsSigningKey(&token, req).await));
    if let Err(err) = xjwt::ParseWithClaims(&token, &mut claims, Some(&|_claims: &xjwt::MapClaims| -> Result<Vec<u8>> {
        lookedUp.lock().take().unwrap_or_else(|| Err(AuthTokenError::Authentication.into()))
    })) {
        return Err(AuthTokenError::Authentication.into());
    }
    let mut owner = true;
    let mut groups: Vec<String> = Vec::new();
    if globalActiveCred.read().AccessKey != claims.AccessKey {
        // Check if the access key is part of users credentials.
        let (u, ok) = globalIAMSys.GetUser(&req.Context(), &claims.AccessKey).await;
        if !ok {
            return Err(AuthTokenError::InvalidAccessKeyID.into());
        }
        let ucred = u.Credentials;
        // get embedded claims
        let (eclaims, s3Err) = checkClaimsFromToken(req, &ucred);
        if s3Err != ErrNone {
            return Err(AuthTokenError::Authentication.into());
        }

        // maps.Copy(claims.MapClaims, eclaims)
        for (k, v) in eclaims.clone().unwrap_or_default() {
            claims.MapClaims.insert(k, v);
        }

        // if root access is disabled, disable all its service accounts and temporary credentials.
        if ucred.ParentUser == globalActiveCred.read().AccessKey && !globalAPIConfig.permitRootAccess() {
            return Err(AuthTokenError::AccessKeyDisabled.into());
        }

        // Now check if we have a sessionPolicy.
        if eclaims.as_ref().map_or(false, |m| m.contains_key(policy::SessionPolicyName)) {
            owner = false;
        } else {
            owner = globalActiveCred.read().AccessKey == ucred.ParentUser;
        }

        groups = ucred.Groups.clone();
    }

    Ok((Some(*claims), groups, owner))
}

// newCachedAuthToken returns the cached token.
pub fn newCachedAuthToken() -> Box<dyn Fn() -> String + Send + Sync> {
    Box::new(|| globalNodeAuthToken.read().clone())
}

// AuthTokenError - rejected internode/request credentials; the Display text travels in peer answers (`toStorageErr`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum AuthTokenError {
    #[error("The access key ID you provided does not exist in our records")]
    InvalidAccessKeyID,
    #[error("The access key you provided is disabled")]
    AccessKeyDisabled,
    #[error("Authentication failed, check your access credentials")]
    Authentication,
    #[error("JWT token missing")]
    NoAuthToken,
    #[error("Skewed authentication date/time")]
    SkewedAuthTime,
    #[error("Malformed authentication input")]
    MalformedAuth,
}

impl s3lite_errkit::WireCode for AuthTokenError {
    const ALL: &'static [AuthTokenError] = &[
        AuthTokenError::InvalidAccessKeyID,
        AuthTokenError::AccessKeyDisabled,
        AuthTokenError::Authentication,
        AuthTokenError::NoAuthToken,
        AuthTokenError::SkewedAuthTime,
        AuthTokenError::MalformedAuth,
    ];
}

s3lite_gostd::typed_error_copy!(AuthTokenError);
