//! PORT OF go-src/internal/config/identity/tls/config.go (126 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::auth;
use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
// TODO(port): pkg env crate mapping assumed at crate::pkg::env
use crate::pkg::env;

// EnvIdentityTLSEnabled is an environment variable that controls whether the X.509
// TLS STS API is enabled. By default, if not set, it is enabled.
pub const ENV_IDENTITY_TLS_ENABLED: &str = "S3LITE_IDENTITY_TLS_ENABLE";

// EnvIdentityTLSSkipVerify is an environment variable that controls whether
// s3.lite verifies the client certificate present by the client
// when requesting temp. credentials.
// By default, s3.lite always verify the client certificate.
//
// The client certificate verification should only be skipped
// when debugging or testing a setup since it allows arbitrary
// clients to obtain temp. credentials with arbitrary policy
// permissions - including admin permissions.
pub const ENV_IDENTITY_TLS_SKIP_VERIFY: &str = "S3LITE_IDENTITY_TLS_SKIP_VERIFY";

// Config contains the STS TLS configuration for generating temp.
// credentials and mapping client certificates to S3 policies.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub enabled: bool,

    // InsecureSkipVerify, if set to true, disables the client
    // certificate verification. It should only be set for
    // debugging or testing purposes.
    #[serde(rename = "skip_verify")]
    pub insecure_skip_verify: bool,
}

pub(crate) const DEFAULT_EXPIRY: Duration = Duration::from_secs(3600);
pub(crate) const MIN_EXPIRY: Duration = Duration::from_secs(15 * 60);
pub(crate) const MAX_EXPIRY: Duration = Duration::from_secs(365 * 24 * 3600);

impl Config {
    // GetExpiryDuration - return parsed expiry duration.
    pub fn get_expiry_duration(&self, dsecs: &str) -> Result<Duration> {
        if dsecs == "" {
            return Ok(DEFAULT_EXPIRY);
        }

        let seconds: i64 = match dsecs.parse() {
            Ok(seconds) => seconds,
            Err(_) => return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry)),
        };

        // time.Duration(d) * time.Second; negative durations are always out of range
        if seconds < 0 {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry));
        }
        let dur = Duration::from_secs(seconds as u64);

        if dur < MIN_EXPIRY || dur > MAX_EXPIRY {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidTokenExpiry));
        }
        Ok(dur)
    }
}

// Lookup returns a new Config by merging the given K/V config
// system with environment variables.
pub fn lookup(kvs: &KVS) -> Result<Config> {
    config::check_valid_keys(config::IDENTITY_TLS_SUB_SYS, kvs, &DEFAULT_KVS, &[])?;
    let mut cfg = Config::default();
    let enabled = env::get_value(ENV_IDENTITY_TLS_ENABLED, "");
    if enabled == "" {
        return Ok(cfg);
    }
    cfg.enabled = config::parse_bool(&enabled)?;
    cfg.insecure_skip_verify = config::parse_bool(&env::get_value(ENV_IDENTITY_TLS_SKIP_VERIFY, &kvs.get_value(SKIP_VERIFY)))?;
    Ok(cfg)
}

pub const SKIP_VERIFY: &str = "skip_verify";

// DefaultKVS is the default K/V config system for
// the STS TLS API.
pub static DEFAULT_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![KV {
        key: SKIP_VERIFY.to_string(),
        value: "off".to_string(),
        ..Default::default()
    }])
});

// Help is the help and description for the STS API K/V configuration.
pub static HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![HelpKV {
        key: SKIP_VERIFY.to_string(),
        description: r#"trust client certificates without verification (default: 'off')"#.to_string(),
        optional: true,
        type_: "on|off".to_string(),
        ..Default::default()
    }])
});
