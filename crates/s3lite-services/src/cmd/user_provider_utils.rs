//! PORT OF go-src/cmd/user-provider-utils.go (141 lines)
#![warn(unused_must_use)]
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
pub async fn get_user_with_provider_with(auth: &AuthCtx<'_>, ctx: &Ctx, user_provider: &str, user: &str, validate: bool) -> Result<String> {
    if user_provider == admin_types::BUILTIN_PROVIDER {
        if validate {
            let (_, found) = auth.iam.iam_sys.get_user(ctx, user).await;
            if !found {
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            }
        }
        Ok(user.to_string())
    } else if user_provider == admin_types::LDAP_PROVIDER {
        ldap_user_with_provider(auth, user, validate)
    } else {
        Err(anyhow::Error::new(IamError::IAMActionNotAllowed))
    }
}

/// The normalized DN of an LDAP user. A user that is not found is accepted (as it is) when it is not validated and
/// parses as a DN.
fn ldap_user_with_provider(auth: &AuthCtx<'_>, user: &str, validate: bool) -> Result<String> {
    if auth.iam.iam_sys.get_users_sys_type() != LDAP_USERS_SYS_TYPE {
        return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
    }
    let ldap_config = auth.iam.iam_sys.ldap_config.read();
    let found = ldap_config.get_validated_dn_for_username(user).ok().flatten();
    if found.is_none() && (validate || !ldap_config.parses_as_dn(user)) {
        return Err(anyhow::Error::new(IamError::NoSuchUser));
    }
    Ok(found.unwrap().norm_dn)
}

// guessUserProvider - guesses the user provider based on the access key and claims.
pub fn guess_user_provider(credentials: &auth::Credentials) -> String {
    if !credentials.is_service_account() && !credentials.is_temp() {
        return admin_types::BUILTIN_PROVIDER.to_string(); // regular users are always internal
    }

    let claims = &credentials.claims;
    if claims.contains_key(LDAP_USER) {
        return admin_types::LDAP_PROVIDER.to_string(); // ldap users
    }

    if claims.contains_key(SUB_CLAIM) {
        // strings.Cut(credentials.ParentUser, getKeySeparator())
        if let Some((provider_prefix, _)) = credentials.parent_user.split_once(get_key_separator().as_str()) {
            return provider_prefix.to_string(); // this is true for certificate and custom providers
        }
        return admin_types::OPEN_ID_PROVIDER.to_string(); // openid users are already hashed, so no separator
    }

    admin_types::BUILTIN_PROVIDER.to_string() // default to internal
}

// getProviderInfoFromClaims - returns the provider info from the claims.
pub fn populate_provider_info_from_claims(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>, provider: &str, response: &mut admin_types::InfoAccessKeyResp) {
    response.user_provider = provider.to_string();
    if provider == admin_types::LDAP_PROVIDER {
        response.ldap_specific_info = get_ldap_info_from_claims(claims);
    } else if provider == admin_types::OPEN_ID_PROVIDER {
        response.open_id_specific_info = get_open_id_info_from_claims_with(auth, claims);
    }
}

pub(crate) fn get_open_id_cfg_name_from_claims_with(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> (String, bool) {
    let role_arn = claims.get(ROLE_ARN_CLAIM);

    let server_config = auth.cfg.server_config.read().clone().unwrap_or_default();
    let configs = match auth.iam.iam_sys.open_id_config.read().get_config_list(&server_config) {
        Ok(configs) => configs,
        Err(_err) => return (String::new(), false),
    };
    for config in configs.iter() {
        if role_arn.and_then(|claim| claim.as_str()) == Some(config.role_arn.as_str()) {
            return (config.name.clone(), true);
        }
    }
    (String::new(), false)
}

pub(crate) fn get_open_id_info_from_claims_with(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> admin_types::OpenIDSpecificAccessKeyInfo {
    let mut info = admin_types::OpenIDSpecificAccessKeyInfo::default();

    let (cfg_name, ok) = get_open_id_cfg_name_from_claims_with(auth, claims);
    if !ok {
        return info;
    }

    info.config_name = cfg_name.clone();
    let display_name_claim = auth.iam.iam_sys.open_id_config.read().get_user_readable_claim(&cfg_name);
    if !display_name_claim.is_empty() {
        let name = claims.get(&display_name_claim).and_then(|claim| claim.as_str()).unwrap_or("").to_string();
        info.display_name = name;
        info.display_name_claim = display_name_claim;
    }
    let id_claim = auth.iam.iam_sys.open_id_config.read().get_user_id_claim(&cfg_name);
    if !id_claim.is_empty() {
        let id = claims.get(&id_claim).and_then(|claim| claim.as_str()).unwrap_or("").to_string();
        info.user_id = id;
        info.user_id_claim = id_claim;
    }

    info
}

pub(crate) fn get_ldap_info_from_claims(claims: &HashMap<String, serde_json::Value>) -> admin_types::LDAPSpecificAccessKeyInfo {
    let mut info = admin_types::LDAPSpecificAccessKeyInfo::default();

    if let Some(name) = claims.get(LDAP_USER).and_then(|claim| claim.as_str()) {
        info.username = name.to_string();
    }

    info
}
