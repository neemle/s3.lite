//! PORT OF go-src/internal/config/identity/openid/openid.go (653 lines)

#![warn(unused_must_use)]

mod constants;
mod err_provider;
mod config;

pub(crate) use constants::{
    CLAIM_NAME, CLAIM_PREFIX, CLAIM_USERINFO, CLIENT_ID, CLIENT_SECRET, CONFIG_URL, DISPLAY_NAME,
    JWKS_URL, KEY_CLOAK_ADMIN_URL, KEY_CLOAK_REALM, REDIRECT_URI, REDIRECT_URI_DYNAMIC,
    ROLE_POLICY, SCOPES, USER_ID_CLAIM, USER_READABLE_CLAIM, VENDOR,
};
pub use constants::{DEFAULT_KVS, DUMMY_ROLE_ARN};
pub(crate) use err_provider::{err_provider_config_not_found, err_single_provider};
pub use err_provider::{enabled, get_default_expiration, lookup_config};
pub use config::Config;

use err_provider::{provider_settings, role_arn_of};
