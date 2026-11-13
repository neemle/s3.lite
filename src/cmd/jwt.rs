//! PORT OF go-src/cmd/jwt.go (139 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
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

pub static errInvalidAccessKeyID: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("The access key ID you provided does not exist in our records");
pub static errAccessKeyDisabled: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("The access key you provided is disabled");
pub static errAuthentication: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Authentication failed, check your access credentials");
pub static errNoAuthToken: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("JWT token missing");
pub static errSkewedAuthTime: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Skewed authentication date/time");
pub static errMalformedAuth: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Malformed authentication input");

pub fn authenticateNode(accessKey: &str, secretKey: &str) -> Result<String> {
    let mut claims = xjwt::NewStandardClaims();
    claims.SetExpiry(std::time::SystemTime::now() + defaultInterNodeJWTExpiry);
    claims.SetAccessKey(accessKey);

    let jwt = jwtgo::NewWithClaims(&*jwtgo::SigningMethodHS512, &*claims);
    jwt.SignedString(secretKey.as_bytes())
}

// Check if the request is authenticated.
// Returns nil if the request is authenticated. errNoAuthToken if token missing.
// Returns errAuthentication for all other errors.
pub fn metricsRequestAuthenticate(req: &http::Request) -> Result<(Option<xjwt::MapClaims>, Vec<String>, bool)> {
    let token = match jwtreq::AuthorizationHeaderExtractor.ExtractToken(req) {
        Ok(token) => token,
        Err(err) => {
            if jwtreq::is_ErrNoTokenInRequest(&err) {
                return Err(errNoAuthToken.into());
            }
            return Err(err);
        }
    };
    let mut claims = xjwt::NewMapClaims();
    if let Err(err) = xjwt::ParseWithClaims(&token, &mut claims, Some(&|claims: &xjwt::MapClaims| -> Result<Vec<u8>> {
        if claims.AccessKey != globalActiveCred.read().AccessKey {
            let (u, ok) = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(globalIAMSys.GetUser(&req.Context(), &claims.AccessKey)));
            if !ok {
                // Credentials will be invalid but for disabled
                // return a different error in such a scenario.
                if u.Credentials.Status == auth::AccountOff {
                    return Err(errAccessKeyDisabled.into());
                }
                return Err(errInvalidAccessKeyID.into());
            }
            let cred = u.Credentials;
            // Expired credentials return error.
            if cred.IsTemp() && cred.IsExpired() {
                return Err(errInvalidAccessKeyID.into());
            }
            return Ok(cred.SecretKey.into_bytes());
        } // this means claims.AccessKey == rootAccessKey
        if !globalAPIConfig.permitRootAccess() {
            // if root access is disabled, fail this request.
            return Err(errAccessKeyDisabled.into());
        }
        Ok(globalActiveCred.read().SecretKey.clone().into_bytes())
    })) {
        return Err(errAuthentication.into());
    }
    let mut owner = true;
    let mut groups: Vec<String> = Vec::new();
    if globalActiveCred.read().AccessKey != claims.AccessKey {
        // Check if the access key is part of users credentials.
        let (u, ok) = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(globalIAMSys.GetUser(&req.Context(), &claims.AccessKey)));
        if !ok {
            return Err(errInvalidAccessKeyID.into());
        }
        let ucred = u.Credentials;
        // get embedded claims
        let (eclaims, s3Err) = checkClaimsFromToken(req, &ucred);
        if s3Err != ErrNone {
            return Err(errAuthentication.into());
        }

        // maps.Copy(claims.MapClaims, eclaims)
        for (k, v) in eclaims.clone().unwrap_or_default() {
            claims.MapClaims.insert(k, v);
        }

        // if root access is disabled, disable all its service accounts and temporary credentials.
        if ucred.ParentUser == globalActiveCred.read().AccessKey && !globalAPIConfig.permitRootAccess() {
            return Err(errAccessKeyDisabled.into());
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
