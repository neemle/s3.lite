//! PORT OF go-src/cmd/user-provider-utils.go (141 lines)
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::pathjoin::get_key_separator;
use anyhow::{Result, anyhow};
use crate::cmd::app_state::cfg;
use crate::cmd::lowered::{AuthCtx, ROLE_ARN_CLAIM, SUB_CLAIM};
use crate::internal::config;
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::hubs::iam::{CredentialLookup, IdentityProviderSettings, PolicyEntityQueries};
use s3lite_s3client::pkg::credentials;
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::iam::{LDAP_USER, LDAP_USERS_SYS_TYPE};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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
    let ldap_config = auth.iam.iam_sys.ldap_config().read();
    let found = ldap_config.get_validated_dn_for_username(user).ok().flatten().map(|result| result.norm_dn);
    accepted_ldap_user(found, user, validate, ldap_config.parses_as_dn(user))
}

/// The internal name of an LDAP user: the normalized DN the directory knows it by; a user the directory does not know is
/// taken as it is when it is not validated and parses as a DN.
fn accepted_ldap_user(found: Option<String>, user: &str, validate: bool, parses_as_dn: bool) -> Result<String> {
    match found {
        Some(norm_dn) => Ok(norm_dn),
        None if !validate && parses_as_dn => Ok(user.to_string()),
        None => Err(anyhow::Error::new(IamError::NoSuchUser)),
    }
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

pub fn get_open_id_cfg_name_from_claims_with(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> (String, bool) {
    let server_config = (*auth.host.server_config.snapshot()).clone().unwrap_or_default();
    let configs = auth.iam.iam_sys.open_id_config().read().get_config_list(&server_config).unwrap_or_default();
    match config_name_of_role(&configs, claims.get(ROLE_ARN_CLAIM)) {
        Some(name) => (name, true),
        None => (String::new(), false),
    }
}

/// The name of the OpenID configuration whose role ARN the claim holds.
fn config_name_of_role(configs: &[admin_types::IDPListItem], role_arn: Option<&serde_json::Value>) -> Option<String> {
    let role_arn = role_arn.and_then(|claim| claim.as_str())?;
    configs.iter().find(|config| config.role_arn == role_arn).map(|config| config.name.clone())
}

pub fn get_open_id_info_from_claims_with(auth: &AuthCtx<'_>, claims: &HashMap<String, serde_json::Value>) -> admin_types::OpenIDSpecificAccessKeyInfo {
    let (cfg_name, ok) = get_open_id_cfg_name_from_claims_with(auth, claims);
    if !ok {
        return admin_types::OpenIDSpecificAccessKeyInfo::default();
    }

    let (display_name_claim, id_claim) = {
        let config = auth.iam.iam_sys.open_id_config().read();
        (config.get_user_readable_claim(&cfg_name), config.get_user_id_claim(&cfg_name))
    };
    open_id_info(&cfg_name, (&display_name_claim, &id_claim), claims)
}

/// What the claims say about the user of an OpenID configuration: the readable name and the ID, each by the claim the
/// configuration names (a claim that is not named is not reported).
fn open_id_info(config_name: &str, (display_name_claim, id_claim): (&str, &str), claims: &HashMap<String, serde_json::Value>) -> admin_types::OpenIDSpecificAccessKeyInfo {
    let text_of = |claim: &str| claims.get(claim).and_then(|value| value.as_str()).unwrap_or("").to_string();
    let mut info = admin_types::OpenIDSpecificAccessKeyInfo { config_name: config_name.to_string(), ..Default::default() };
    if !display_name_claim.is_empty() {
        info.display_name = text_of(display_name_claim);
        info.display_name_claim = display_name_claim.to_string();
    }
    if !id_claim.is_empty() {
        info.user_id = text_of(id_claim);
        info.user_id_claim = id_claim.to_string();
    }
    info
}

pub fn get_ldap_info_from_claims(claims: &HashMap<String, serde_json::Value>) -> admin_types::LDAPSpecificAccessKeyInfo {
    let mut info = admin_types::LDAPSpecificAccessKeyInfo::default();

    if let Some(name) = claims.get(LDAP_USER).and_then(|claim| claim.as_str()) {
        info.username = name.to_string();
    }

    info
}

#[cfg(test)]
mod tests;
