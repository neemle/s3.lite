//! PORT OF go-src/internal/config/browser/browser.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;

// Browser sub-system constants
// browserCSPPolicy setting name for Content-Security-Policy response header value
pub const browserCSPPolicy: &str = "csp_policy";
// browserHSTSSeconds setting name for Strict-Transport-Security response header, amount of seconds for 'max-age'
pub const browserHSTSSeconds: &str = "hsts_seconds";
// browserHSTSIncludeSubdomains setting name for Strict-Transport-Security response header 'includeSubDomains' flag (true or false)
pub const browserHSTSIncludeSubdomains: &str = "hsts_include_subdomains";
// browserHSTSPreload setting name for Strict-Transport-Security response header 'preload' flag (true or false)
pub const browserHSTSPreload: &str = "hsts_preload";
// browserReferrerPolicy setting name for Referrer-Policy response header
pub const browserReferrerPolicy: &str = "referrer_policy";

pub const EnvBrowserCSPPolicy: &str = "MINIO_BROWSER_CONTENT_SECURITY_POLICY";
pub const EnvBrowserHSTSSeconds: &str = "MINIO_BROWSER_HSTS_SECONDS";
pub const EnvBrowserHSTSIncludeSubdomains: &str = "MINIO_BROWSER_HSTS_INCLUDE_SUB_DOMAINS";
pub const EnvBrowserHSTSPreload: &str = "MINIO_BROWSER_HSTS_PRELOAD";
pub const EnvBrowserReferrerPolicy: &str = "MINIO_BROWSER_REFERRER_POLICY";

// DefaultKVS - default storage class config
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
    config::KVS(vec![
        config::KV {
            Key: browserCSPPolicy.to_string(),
            Value: "default-src 'self' 'unsafe-eval' 'unsafe-inline'; script-src 'self' https://unpkg.com;  connect-src 'self' https://unpkg.com;".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: browserHSTSSeconds.to_string(),
            Value: "0".to_string(),
            ..Default::default()
        },
        config::KV {
            Key: browserHSTSIncludeSubdomains.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: browserHSTSPreload.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: browserReferrerPolicy.to_string(),
            Value: "strict-origin-when-cross-origin".to_string(),
            ..Default::default()
        },
    ])
});

// configLock is a global lock for browser config
pub static configLock: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

// Config storage class configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "csp_policy")]
    pub CSPPolicy: String,
    #[serde(rename = "hsts_seconds")]
    pub HSTSSeconds: i64,
    #[serde(rename = "hsts_include_subdomains")]
    pub HSTSIncludeSubdomains: bool,
    #[serde(rename = "hsts_preload")]
    pub HSTSPreload: bool,
    #[serde(rename = "referrer_policy")]
    pub ReferrerPolicy: String,
}

impl Config {
    // Update Updates browser with new config
    pub fn Update(&mut self, newCfg: Config) {
        let _g = configLock.write();
        self.CSPPolicy = newCfg.CSPPolicy;
        self.HSTSSeconds = newCfg.HSTSSeconds;
        self.HSTSIncludeSubdomains = newCfg.HSTSIncludeSubdomains;
        self.HSTSPreload = newCfg.HSTSPreload;
        self.ReferrerPolicy = newCfg.ReferrerPolicy;
    }

    // GetCSPolicy - Get the Content security Policy
    pub fn GetCSPolicy(&self) -> String {
        let _g = configLock.read();
        self.CSPPolicy.clone()
    }

    // GetHSTSSeconds - Get the Content security Policy
    pub fn GetHSTSSeconds(&self) -> i64 {
        let _g = configLock.read();
        self.HSTSSeconds
    }

    // IsHSTSIncludeSubdomains - is HSTS 'includeSubdomains' directive enabled
    pub fn IsHSTSIncludeSubdomains(&self) -> String {
        let _g = configLock.read();
        if self.HSTSSeconds > 0 && self.HSTSIncludeSubdomains {
            return config::EnableOn.to_string();
        }
        config::EnableOff.to_string()
    }

    // IsHSTSPreload - is HSTS 'preload' directive enabled
    pub fn IsHSTSPreload(&self) -> String {
        let _g = configLock.read();
        if self.HSTSSeconds > 0 && self.HSTSPreload {
            return config::EnableOn.to_string();
        }
        config::EnableOff.to_string()
    }

    // GetReferPolicy - Get the ReferPolicy
    pub fn GetReferPolicy(&self) -> String {
        let _g = configLock.read();
        self.ReferrerPolicy.clone()
    }
}

// LookupConfig - lookup api config and override with valid environment settings if any.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config {
        CSPPolicy: env::Get(EnvBrowserCSPPolicy, &kvs.GetWithDefault(browserCSPPolicy, &DefaultKVS)),
        HSTSSeconds: 0,
        HSTSIncludeSubdomains: true,
        HSTSPreload: true,
        ReferrerPolicy: "strict-origin-when-cross-origin".to_string(),
    };

    config::CheckValidKeys(config::BrowserSubSys, &kvs, &DefaultKVS, &[])?;

    let hstsIncludeSubdomains = env::Get(EnvBrowserHSTSIncludeSubdomains, &kvs.GetWithDefault(browserHSTSIncludeSubdomains, &DefaultKVS)) == config::EnableOn;
    let hstsPreload = env::Get(EnvBrowserHSTSPreload, &kvs.Get(browserHSTSPreload)) == config::EnableOn;

    let hstsSeconds: i64 = env::Get(EnvBrowserHSTSSeconds, &kvs.GetWithDefault(browserHSTSSeconds, &DefaultKVS)).parse::<i64>()?;

    cfg.HSTSSeconds = hstsSeconds;
    cfg.HSTSIncludeSubdomains = hstsIncludeSubdomains;
    cfg.HSTSPreload = hstsPreload;

    let referrerPolicy = env::Get(EnvBrowserReferrerPolicy, &kvs.GetWithDefault(browserReferrerPolicy, &DefaultKVS));
    match referrerPolicy.as_str() {
        "no-referrer" | "no-referrer-when-downgrade" | "origin" | "origin-when-cross-origin" | "same-origin" | "strict-origin" | "strict-origin-when-cross-origin" | "unsafe-url" => {
            cfg.ReferrerPolicy = referrerPolicy;
        }
        _ => {
            return Err(anyhow!("invalid value {} for {}", referrerPolicy, browserReferrerPolicy));
        }
    }

    Ok(cfg)
}
