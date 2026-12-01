//! PORT OF go-src/internal/config/policy/opa/config.go (230 lines)
#![warn(unused_must_use)]
use crate::internal::config::policy::opa::legacy::{ENV_IAM_OPA_AUTH_TOKEN, ENV_IAM_OPA_URL};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::internal::config::endpoint::EndpointProbe;

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

// Env IAM OPA URL
pub const URL: &str = "url";
pub(crate) const AUTH_TOKEN: &str = "auth_token";

pub(crate) const ENV_POLICY_OPA_URL: &str = "S3LITE_POLICY_OPA_URL";
pub(crate) const ENV_POLICY_OPA_AUTH_TOKEN: &str = "S3LITE_POLICY_OPA_AUTH_TOKEN";

// DefaultKVS - default config for OPA config
pub static DEFAULT_KVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: URL.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        config::KV {
            key: AUTH_TOKEN.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
    ])
});

// Args opa general purpose policy engine configuration.
// TODO(port): Transport is http.RoundTripper in Go; mapped to a reqwest client.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Args {
    #[serde(rename = "url")]
    pub url: Option<xnet::URL>,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(skip)]
    pub transport: Option<reqwest::Client>,
    #[serde(skip)]
    pub close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,
}

// Enabled returns if opa is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    kvs.get_value(URL) != ""
}

// LookupConfig lookup Opa from config, override with any ENVs.
pub async fn lookup_config(kv: &config::KVS, transport: Option<reqwest::Client>, close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>) -> Result<Args> {
    config::check_valid_keys(config::POLICY_OPA_SUB_SYS, kv, &DEFAULT_KVS, &[])?;

    let mut opa_url = env::get_value(ENV_IAM_OPA_URL, "");
    if opa_url == "" {
        opa_url = env::get_value(ENV_POLICY_OPA_URL, &kv.get_value(URL));
        if opa_url == "" {
            return Ok(Args::default());
        }
    }
    let mut auth_token = env::get_value(ENV_IAM_OPA_AUTH_TOKEN, "");
    if auth_token == "" {
        auth_token = env::get_value(ENV_POLICY_OPA_AUTH_TOKEN, &kv.get_value(AUTH_TOKEN));
    }

    let url = xnet::parse_httpurl(&opa_url)?;
    EndpointProbe { url: &url, auth_token: &auth_token, client: transport.as_ref(), response_hook: close_resp_fn.as_ref() }.send().await?;
    Ok(Args { url: Some(url), auth_token, transport, close_resp_fn })
}
