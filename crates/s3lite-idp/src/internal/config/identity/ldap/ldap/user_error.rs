use crate::internal::pkg::go_ldap as ldap;
use crate::internal::pkg::ldap as xldap;
use crate::prelude::{Error, Result};
use crate::internal::config::identity::ldap::config::{Config, MAX_LDAP_EXPIRY, MIN_LDAP_EXPIRY};
use anyhow::anyhow;
use std::collections::HashMap;
use std::time::Duration;
use crate::internal::auth;
use crate::s3_client::pkg::set;
use crate::internal::config::identity::ldap::ldap::auth_error::AuthError;

// The text of the "user not found" failure of the LDAP client (matched case-insensitively).
pub(crate) fn is_user_dn_not_found_error(err: &Error) -> bool {
    err.to_string().to_lowercase().contains("user dn not found for")
}

pub(crate) fn wrap_auth_error(err: Error) -> Error {
    anyhow::Error::new(AuthError(err))
}

/// IsAuthError reports whether err is an LDAP authentication failure.
pub fn is_auth_error(err: &Error) -> bool {
    err.chain().any(|cause| cause.downcast_ref::<AuthError>().is_some())
}

// isUserDNMissing - whether the directory has no entry `dn` that matches the filter.
pub(super) fn is_user_dn_missing(connection: &mut ldap::Conn, dn: &str, filter: &str) -> Result<bool> {
    // only the DN is needed, so no attributes are requested
    let search_request = ldap::SearchRequest {
        base_dn: dn.to_string(),
        scope: ldap::SCOPE_BASE_OBJECT,
        filter: filter.to_string(),
        ..Default::default()
    };
    match connection.search_entries(&search_request) {
        Ok(response) => Ok(response.entries.is_empty()),
        // Object does not exist error?
        Err(error) if ldap::is_error_with_code(&error, 32) => Ok(true),
        Err(error) => Err(error),
    }
}
