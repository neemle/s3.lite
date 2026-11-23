use crate::internal::pkg::net as xnet;
use crate::internal::config::identity::openid::jwt::{CloseRespFn, PublicKeys, parse_discovery_doc};
use crate::internal::config::identity::openid::providercfg::{ProviderCfg, new_provider_cfg_from_config};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::{admin_types, arn, auth, config};
use crate::s3_client::pkg::set;
use crate::internal::pkg::{env, policy};
use base64::Engine;
use sha1::Digest;
use std::time::Duration;
use crate::internal::config::identity::openid::provider;

// OpenID keys and envs.
pub(crate) const CLIENT_ID: &str = "client_id";

pub(crate) const CLIENT_SECRET: &str = "client_secret";

pub(crate) const CONFIG_URL: &str = "config_url";

pub(crate) const CLAIM_NAME: &str = "claim_name";

pub(crate) const CLAIM_USERINFO: &str = "claim_userinfo";

pub(crate) const ROLE_POLICY: &str = "role_policy";

pub(crate) const DISPLAY_NAME: &str = "display_name";

pub(crate) const USER_READABLE_CLAIM: &str = "user_readable_claim";

pub(crate) const USER_ID_CLAIM: &str = "user_id_claim";

pub(crate) const SCOPES: &str = "scopes";

pub(crate) const REDIRECT_URI: &str = "redirect_uri";

pub(crate) const REDIRECT_URI_DYNAMIC: &str = "redirect_uri_dynamic";

pub(crate) const VENDOR: &str = "vendor";

// Vendor specific ENV only enabled if the Vendor matches == "vendor"
pub(crate) const KEY_CLOAK_REALM: &str = "keycloak_realm";

pub(crate) const KEY_CLOAK_ADMIN_URL: &str = "keycloak_admin_url";

// Removed params
pub(crate) const JWKS_URL: &str = "jwks_url";

pub(crate) const CLAIM_PREFIX: &str = "claim_prefix";

// DefaultKVS - default config for OpenID config
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV { key: config::ENABLE.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: DISPLAY_NAME.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: CONFIG_URL.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: CLIENT_ID.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: CLIENT_SECRET.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: CLAIM_NAME.to_string(), value: policy::POLICY_NAME.to_string(), ..Default::default() },
        config::KV { key: CLAIM_USERINFO.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: ROLE_POLICY.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: CLAIM_PREFIX.to_string(), value: String::new(), hidden_if_empty: true, ..Default::default() },
        config::KV { key: REDIRECT_URI.to_string(), value: String::new(), hidden_if_empty: true, ..Default::default() },
        config::KV { key: REDIRECT_URI_DYNAMIC.to_string(), value: "off".to_string(), ..Default::default() },
        config::KV { key: SCOPES.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: VENDOR.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: KEY_CLOAK_REALM.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: KEY_CLOAK_ADMIN_URL.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: USER_READABLE_CLAIM.to_string(), value: String::new(), ..Default::default() },
        config::KV { key: USER_ID_CLAIM.to_string(), value: String::new(), ..Default::default() },
    ])
});

/// DummyRoleARN is used to indicate that the user associated with it was
/// authenticated via policy-claim based OpenID provider.
pub static DUMMY_ROLE_ARN: std::sync::LazyLock<arn::ARN> = std::sync::LazyLock::new(|| {
    // the fixed resource id is valid, so the constructor cannot refuse it
    arn::new_iam_role_arn("dummy-internal", "").unwrap_or_default()
});
