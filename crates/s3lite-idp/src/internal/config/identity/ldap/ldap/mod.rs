//! PORT OF go-src/internal/config/identity/ldap/ldap.go (461 lines)

#![warn(unused_must_use)]

mod user_error;
mod auth_error;
mod config_impls;

pub(crate) use user_error::{is_user_dn_not_found_error, wrap_auth_error};
pub use user_error::is_auth_error;

use user_error::{is_user_dn_missing};
use auth_error::{AuthError};
