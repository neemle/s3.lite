//! Vendor specific user directory of an OpenID provider (Keycloak is the only vendor): the user record and the
//! "access token expired" error that tells the caller to log in again.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Error;
use serde::{Deserialize, Serialize};

/// User represents information about user.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct User {
    #[serde(rename = "username", default)]
    pub name: String,
    #[serde(rename = "id", default)]
    pub id: String,
    #[serde(rename = "enabled", default)]
    pub enabled: bool,
}

/// The directory refused the access token (it expired or is not authorized).
#[derive(Debug, thiserror::Error)]
#[error("access_token expired or unauthorized")]
struct AccessTokenExpired;

pub(super) fn err_access_token_expired() -> Error {
    anyhow::Error::new(AccessTokenExpired)
}

/// err == ErrAccessTokenExpired
pub fn is_err_access_token_expired(err: &Error) -> bool {
    err.downcast_ref::<AccessTokenExpired>().is_some()
}
