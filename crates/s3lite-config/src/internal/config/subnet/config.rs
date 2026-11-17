//! PORT OF go-src/internal/config/subnet/config.go (138 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::pkg::net as xnet;

// DefaultKVS - default KV config for subnet settings
pub static DefaultKVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: config::License.to_string(), // Deprecated Dec 2021
            Value: "".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: config::APIKey.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: config::Proxy.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
    ])
});

// Config represents the subnet related configuration
// TODO(port): transport is http.RoundTripper in Go; mapped to a reqwest client.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    // The subnet license token - Deprecated Dec 2021
    #[serde(rename = "license")]
    pub License: String,

    // The subnet api key
    #[serde(rename = "apiKey")]
    pub APIKey: String,

    // The HTTP(S) proxy URL to use for connecting to SUBNET
    #[serde(rename = "proxy")]
    pub Proxy: String,

    // Transport configured with proxy_url if set optionally.
    #[serde(skip)]
    transport: Option<reqwest::Client>,

    // The subnet base URL
    #[serde(skip)]
    pub BaseURL: String,
}

impl Config {
    // Registered reports false because s3.lite does not use s3.lite SUBNET. The
    // inherited credentials remain parseable for configuration compatibility.
    pub fn Registered(&self) -> bool {
        false
    }

    // ApplyEnv - applies the current subnet config to Console UI specific environment variables.
    pub fn ApplyEnv(&self) {
        // Do not expose inherited commercial-service credentials or an endpoint to
        // the embedded Console. These names are outputs, not the input
        // compatibility surface.
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("CONSOLE_SUBNET_LICENSE") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("CONSOLE_SUBNET_API_KEY") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("CONSOLE_SUBNET_PROXY") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("CONSOLE_SUBNET_URL") };
    }

    // Update - in-place update with new license and registration information.
    pub fn Update(&mut self, ncfg: Config, isDevEnv: bool) {
        self.License = ncfg.License;
        self.APIKey = ncfg.APIKey;
        self.Proxy = ncfg.Proxy;
        self.transport = None;
        self.BaseURL = "".to_string();

        // Retain the hidden compatibility input but deliberately ignore its value.
        let _ = s3lite_kernel::pkg::envname::var("_S3LITE_SUBNET_URL");
        let _ = isDevEnv;
    }
}

// LookupConfig - lookup config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS, transport: Option<reqwest::Client>) -> Result<Config> {
    let mut cfg = Config::default();
    config::CheckValidKeys(config::SubnetSubSys, kvs, &DefaultKVS, &[])?;

    let mut proxyURL: Option<xnet::URL> = None;
    let proxy = env::Get(config::EnvSrvSubnetProxy, &kvs.Get(config::Proxy));
    if proxy.len() > 0 {
        proxyURL = Some(xnet::ParseHTTPURL(&proxy)?);
    }

    cfg.License = env::Get(config::EnvSrvSubnetLicense, &kvs.Get(config::License)).trim().to_string();
    cfg.APIKey = env::Get(config::EnvSrvSubnetAPIKey, &kvs.Get(config::APIKey)).trim().to_string();
    cfg.Proxy = proxy;

    if transport.is_none() {
        // when transport is nil, it means we are just validating the
        // inputs not performing any network calls.
        return Ok(cfg);
    }

    // Make sure to clone the transport before editing the ProxyURL
    if let Some(proxyURL) = proxyURL {
        // TODO(port): tr.Clone() + ctransport.Proxy = http.ProxyURL(..); reqwest clients can't be
        // cloned and re-proxied, so build a fresh client with the proxy.
        let ctransport = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(proxyURL.String())?)
            .build()?;
        cfg.transport = Some(ctransport);
    } else {
        cfg.transport = transport;
    }

    Ok(cfg)
}
