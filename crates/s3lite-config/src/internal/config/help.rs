//! PORT OF go-src/internal/config/help.go (102 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

/// HelpKV - implements help messages for keys
/// with value as description of the keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HelpKV {
    #[serde(rename = "key", default)]
    pub Key: String,
    #[serde(rename = "type", default)]
    pub Type: String,
    #[serde(rename = "description", default)]
    pub Description: String,
    #[serde(rename = "optional", default)]
    pub Optional: bool,

    /// Indicates if the value contains sensitive info that shouldn't be exposed
    /// in certain apis (such as Health Diagnostics/Callhome)
    #[serde(skip)]
    pub Sensitive: bool,

    /// Indicates if the value is a secret such as a password that shouldn't be
    /// exposed by the server
    #[serde(skip)]
    pub Secret: bool,

    /// Indicates if sub-sys supports multiple targets.
    #[serde(rename = "multipleTargets", default)]
    pub MultipleTargets: bool,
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
    pub fn Lookup(&self, key: &str) -> (HelpKV, bool) {
        for hkv in self.0.iter() {
            if hkv.Key == key {
                return (hkv.clone(), true);
            }
        }
        (HelpKV::default(), false)
    }
}

/// DefaultComment used across all sub-systems.
pub const DefaultComment: &str = "optionally add a comment to this setting";

// Region help is documented in default config
pub static SiteHelp: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            Key: NameKey.to_string(),
            Type: "string".to_string(),
            Description: r#"name for the site e.g. "cal-rack0""#.to_string(),
            Optional: true,
            ..Default::default()
        },
        HelpKV {
            Key: RegionKey.to_string(),
            Type: "string".to_string(),
            Description: r#"name of the location of the server e.g. "us-west-1""#.to_string(),
            Optional: true,
            ..Default::default()
        },
        HelpKV {
            Key: Comment.to_string(),
            Type: "sentence".to_string(),
            Description: DefaultComment.to_string(),
            Optional: true,
            ..Default::default()
        },
    ])
});

pub static RegionHelp: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            Key: RegionName.to_string(),
            Type: "string".to_string(),
            Description: r#"[DEPRECATED] name of the location of the server e.g. "us-west-rack2""#.to_string(),
            Optional: true,
            ..Default::default()
        },
        HelpKV {
            Key: Comment.to_string(),
            Type: "sentence".to_string(),
            Description: DefaultComment.to_string(),
            Optional: true,
            ..Default::default()
        },
    ])
});

/// DefaultHelpPostfix - Helper function to add (default: $value) messages in config help
pub fn DefaultHelpPostfix(subsystem: &KVS, key: &str) -> String {
    let (val, found) = subsystem.Lookup(key);
    if !found || val == "" {
        return String::new();
    }
    format!(" (default: '{}')", val)
}
