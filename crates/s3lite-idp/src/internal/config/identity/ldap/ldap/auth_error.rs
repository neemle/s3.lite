use crate::internal::pkg::go_ldap as ldap;
use crate::internal::pkg::ldap as xldap;
use crate::prelude::{Error, Result};
use crate::internal::config::identity::ldap::config::{Config, MAX_LDAP_EXPIRY, MIN_LDAP_EXPIRY};
use anyhow::anyhow;
use std::collections::HashMap;
use std::time::Duration;
use crate::internal::auth;
use crate::s3_client::pkg::set;

/// authError marks authentication failures without changing the returned
/// message, so callers can distinguish auth failures from upstream outages.
#[derive(Debug)]
pub(super) struct AuthError(pub(super) Error);

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for AuthError {}
