//! PORT OF go-src/cmd/user-provider-utils.go (141 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "context", "strings"
// "madmin-go/v3"
// "internal/auth"
use crate::internal::auth;
use crate::admin_types;

// getUserWithProvider - returns the appropriate internal username based on the user provider.
// if validate is true, an error is returned if the user does not exist.
pub async fn getUserWithProviderWith(auth: &AuthCtx<'_>, ctx: &Ctx, userProvider: &str, user: &str, validate: bool) -> Result<String> {
    if userProvider == admin_types::BuiltinProvider {
        if validate {
            let (_, ok) = auth.iam.iam_sys.GetUser(ctx, user).await;
            if !ok {
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            }
        }
        Ok(user.to_string())
    } else if userProvider == admin_types::LDAPProvider {
        if auth.iam.iam_sys.GetUsersSysType() != LDAPUsersSysType {
            return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
        }
        let (res, mut err) = match auth.iam.iam_sys.LDAPConfig.read().GetValidatedDNForUsername(user) {
            Ok(res) => (res, None),
            Err(e) => (None, Some(e)),
        };
        if res.is_none() {
            err = Some(anyhow::Error::new(IamError::NoSuchUser));
        }
        if let Some(err) = err {
            if validate {
                return Err(err);
            }
            if !auth.iam.iam_sys.LDAPConfig.read().ParsesAsDN(user) {
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            }
        }
        Ok(res.unwrap().NormDN)
    } else {
        Err(anyhow::Error::new(IamError::IAMActionNotAllowed))
    }
}

// guessUserProvider - guesses the user provider based on the access key and claims.
pub fn guessUserProvider(credentials: &auth::Credentials) -> String {
    if !credentials.IsServiceAccount() && !credentials.IsTemp() {
        return admin_types::BuiltinProvider.to_string(); // regular users are always internal
    }

    let claims = &credentials.Claims;
    if claims.contains_key(ldapUser) {
        return admin_types::LDAPProvider.to_string(); // ldap users
    }

    if claims.contains_key(subClaim) {
        // strings.Cut(credentials.ParentUser, getKeySeparator())
        if let Some((providerPrefix, _)) = credentials.ParentUser.split_once(getKeySeparator().as_str()) {
            return providerPrefix.to_string(); // this is true for certificate and custom providers
        }
        return admin_types::OpenIDProvider.to_string(); // openid users are already hashed, so no separator
    }

    admin_types::BuiltinProvider.to_string() // default to internal
}

// getProviderInfoFromClaims - returns the provider info from the claims.
pub fn populateProviderInfoFromClaims(claims: &HashMap<String, serde_json::Value>, provider: &str, resp: &mut admin_types::InfoAccessKeyResp) {
    resp.UserProvider = provider.to_string();
    if provider == admin_types::LDAPProvider {
        resp.LDAPSpecificInfo = getLDAPInfoFromClaims(claims);
    } else if provider == admin_types::OpenIDProvider {
        resp.OpenIDSpecificInfo = getOpenIDInfoFromClaims(claims);
    }
}

pub fn getOpenIDCfgNameFromClaimsWith(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> (String, bool) {
    let roleArn = claims.get(roleArnClaim);

    let s = auth.cfg.server_config.read().clone().unwrap_or_default();
    let configs = match auth.iam.iam_sys.OpenIDConfig.read().GetConfigList(&s) {
        Ok(c) => c,
        Err(err) => return (String::new(), false),
    };
    for cfg in configs.iter() {
        if roleArn.and_then(|v| v.as_str()) == Some(cfg.RoleARN.as_str()) {
            return (cfg.Name.clone(), true);
        }
    }
    (String::new(), false)
}

pub fn getOpenIDInfoFromClaimsWith(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> admin_types::OpenIDSpecificAccessKeyInfo {
    let mut info = admin_types::OpenIDSpecificAccessKeyInfo::default();

    let (cfgName, ok) = getOpenIDCfgNameFromClaimsWith(auth, claims);
    if !ok {
        return info;
    }

    info.ConfigName = cfgName.clone();
    let displayNameClaim = auth.iam.iam_sys.OpenIDConfig.read().GetUserReadableClaim(&cfgName);
    if !displayNameClaim.is_empty() {
        let name = claims.get(&displayNameClaim).and_then(|v| v.as_str()).unwrap_or("").to_string();
        info.DisplayName = name;
        info.DisplayNameClaim = displayNameClaim;
    }
    let idClaim = auth.iam.iam_sys.OpenIDConfig.read().GetUserIDClaim(&cfgName);
    if !idClaim.is_empty() {
        let id = claims.get(&idClaim).and_then(|v| v.as_str()).unwrap_or("").to_string();
        info.UserID = id;
        info.UserIDClaim = idClaim;
    }

    info
}

pub fn getOpenIDInfoFromClaims(claims: &HashMap<String, serde_json::Value>) -> admin_types::OpenIDSpecificAccessKeyInfo {
    getOpenIDInfoFromClaimsWith(&AuthCtx::global(), claims)
}

pub fn getLDAPInfoFromClaims(claims: &HashMap<String, serde_json::Value>) -> admin_types::LDAPSpecificAccessKeyInfo {
    let mut info = admin_types::LDAPSpecificAccessKeyInfo::default();

    if let Some(name) = claims.get(ldapUser).and_then(|v| v.as_str()) {
        info.Username = name.to_string();
    }

    info
}
