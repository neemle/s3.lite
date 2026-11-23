//! PORT OF go-src/internal/config/help.go (102 lines)
#![warn(unused_must_use)]
use crate::internal::config::config::{COMMENT, KVS, NAME_KEY, REGION_KEY, REGION_NAME};
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use rustls::pki_types::pem::PemObject as _;

use std::sync::LazyLock;

/// HelpKV - implements help messages for keys
/// with value as description of the keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HelpKV {
    #[serde(rename = "key", default)]
    pub key: String,
    #[serde(rename = "type", default)]
    pub type_: String,
    #[serde(rename = "description", default)]
    pub description: String,
    #[serde(rename = "optional", default)]
    pub optional: bool,

    /// Indicates if the value contains sensitive info that shouldn't be exposed
    /// in certain apis (such as Health Diagnostics/Callhome)
    #[serde(skip)]
    pub sensitive: bool,

    /// Indicates if the value is a secret such as a password that shouldn't be
    /// exposed by the server
    #[serde(skip)]
    pub secret: bool,

    /// Indicates if sub-sys supports multiple targets.
    #[serde(rename = "multipleTargets", default)]
    pub multiple_targets: bool,
}

/// HelpKVS - implement order of keys help messages.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HelpKVS(pub Vec<HelpKV>);

impl std::ops::Deref for HelpKVS {
    type Target = Vec<HelpKV>;
    fn deref(&self) -> &Vec<HelpKV> {
        &self.0
    }
}

impl std::ops::DerefMut for HelpKVS {
    fn deref_mut(&mut self) -> &mut Vec<HelpKV> {
        &mut self.0
    }
}

impl HelpKVS {
    /// Lookup - lookup a key from help kvs.
    pub fn lookup(&self, key: &str) -> (HelpKV, bool) {
        for hkv in self.0.iter() {
            if hkv.key == key {
                return (hkv.clone(), true);
            }
        }
        (HelpKV::default(), false)
    }
}

/// DefaultComment used across all sub-systems.
pub const DEFAULT_COMMENT: &str = "optionally add a comment to this setting";

// Region help is documented in default config
pub static SITE_HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            key: NAME_KEY.to_string(),
            type_: "string".to_string(),
            description: r#"name for the site e.g. "cal-rack0""#.to_string(),
            optional: true,
            ..Default::default()
        },
        HelpKV {
            key: REGION_KEY.to_string(),
            type_: "string".to_string(),
            description: r#"name of the location of the server e.g. "us-west-1""#.to_string(),
            optional: true,
            ..Default::default()
        },
        HelpKV {
            key: COMMENT.to_string(),
            type_: "sentence".to_string(),
            description: DEFAULT_COMMENT.to_string(),
            optional: true,
            ..Default::default()
        },
    ])
});

pub static REGION_HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            key: REGION_NAME.to_string(),
            type_: "string".to_string(),
            description: r#"[DEPRECATED] name of the location of the server e.g. "us-west-rack2""#.to_string(),
            optional: true,
            ..Default::default()
        },
        HelpKV {
            key: COMMENT.to_string(),
            type_: "sentence".to_string(),
            description: DEFAULT_COMMENT.to_string(),
            optional: true,
            ..Default::default()
        },
    ])
});

/// DefaultHelpPostfix - Helper function to add (default: $value) messages in config help
pub fn default_help_postfix(subsystem: &KVS, key: &str) -> String {
    let (value, found) = subsystem.lookup(key);
    if !found || value == "" {
        return String::new();
    }
    format!(" (default: '{}')", value)
}
