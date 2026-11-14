//! PORT OF go-src/internal/config/identity/tls/config.go (126 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use crate::internal::auth;
use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
// TODO(port): silo-pkg env crate mapping assumed at crate::pkg::env
use crate::pkg::env;

// EnvIdentityTLSEnabled is an environment variable that controls whether the X.509
// TLS STS API is enabled. By default, if not set, it is enabled.
pub const EnvIdentityTLSEnabled: &str = "MINIO_IDENTITY_TLS_ENABLE";

// EnvIdentityTLSSkipVerify is an environment variable that controls whether
// MinIO verifies the client certificate present by the client
// when requesting temp. credentials.
// By default, MinIO always verify the client certificate.
//
// The client certificate verification should only be skipped
// when debugging or testing a setup since it allows arbitrary
// clients to obtain temp. credentials with arbitrary policy
// permissions - including admin permissions.
pub const EnvIdentityTLSSkipVerify: &str = "MINIO_IDENTITY_TLS_SKIP_VERIFY";

// Config contains the STS TLS configuration for generating temp.
// credentials and mapping client certificates to S3 policies.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub Enabled: bool,

    // InsecureSkipVerify, if set to true, disables the client
    // certificate verification. It should only be set for
    // debugging or testing purposes.
    #[serde(rename = "skip_verify")]
    pub InsecureSkipVerify: bool,
}

pub const defaultExpiry: Duration = Duration::from_secs(3600);
pub const minExpiry: Duration = Duration::from_secs(15 * 60);
pub const maxExpiry: Duration = Duration::from_secs(365 * 24 * 3600);

impl Config {
    // GetExpiryDuration - return parsed expiry duration.
    pub fn GetExpiryDuration(&self, dsecs: &str) -> Result<Duration> {
        if dsecs == "" {
            return Ok(defaultExpiry);
        }

        let d: i64 = match dsecs.parse() {
            Ok(d) => d,
            Err(_) => return Err(auth::ErrInvalidDuration.clone_err()),
        };

        // time.Duration(d) * time.Second; negative durations are always out of range
        if d < 0 {
            return Err(auth::ErrInvalidDuration.clone_err());
        }
        let dur = Duration::from_secs(d as u64);

        if dur < minExpiry || dur > maxExpiry {
            return Err(auth::ErrInvalidDuration.clone_err());
        }
        Ok(dur)
    }
}

// Lookup returns a new Config by merging the given K/V config
// system with environment variables.
pub fn Lookup(kvs: &KVS) -> Result<Config> {
    config::CheckValidKeys(config::IdentityTLSSubSys, kvs, &DefaultKVS, &[])?;
    let mut cfg = Config::default();
    let v = env::Get(EnvIdentityTLSEnabled, "");
    if v == "" {
        return Ok(cfg);
    }
    cfg.Enabled = config::ParseBool(&v)?;
    cfg.InsecureSkipVerify = config::ParseBool(&env::Get(EnvIdentityTLSSkipVerify, &kvs.Get(skipVerify)))?;
    Ok(cfg)
}

pub const skipVerify: &str = "skip_verify";

// DefaultKVS is the default K/V config system for
// the STS TLS API.
pub static DefaultKVS: Lazy<KVS> = Lazy::new(|| {
    KVS(vec![KV {
        Key: skipVerify.to_string(),
        Value: "off".to_string(),
        ..Default::default()
    }])
});

// Help is the help and description for the STS API K/V configuration.
pub static Help: Lazy<HelpKVS> = Lazy::new(|| {
    HelpKVS(vec![HelpKV {
        Key: skipVerify.to_string(),
        Description: r#"trust client certificates without verification (default: 'off')"#.to_string(),
        Optional: true,
        Type: "on|off".to_string(),
        ..Default::default()
    }])
});
