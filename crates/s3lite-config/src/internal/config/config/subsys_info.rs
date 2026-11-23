use crate::internal::config::help::{HelpKV, HelpKVS};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use parking_lot::RwLock;
use crate::consts;
use s3lite_s3client::set;
use crate::internal::config::constants::{ENV_REGION, ENV_REGION_NAME, ENV_SITE_NAME, ENV_SITE_REGION};
use crate::prelude::Result;
use std::io::{BufRead, Read};
use crate::pkg::env;
use crate::internal::config::config::constants_default::{DEFAULT, ENABLE, ENABLE_ON, ENV_SEPARATOR, KV_COMMENT, KV_NEWLINE, KV_SPACE_SEPARATOR, SUB_SYSTEM_SEPARATOR};
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::env_pair::EnvPair;

/// SubsysInfo holds config info for a subsystem target.
#[derive(Debug, Clone, Default)]
pub struct SubsysInfo {
    pub sub_sys: String,
    pub target: String,
    pub defaults: KVS,
    pub config: KVS,

    /// map of config parameter name to EnvPair.
    pub env_map: HashMap<String, EnvPair>,
}

impl SubsysInfo {
/// AddEnvString adds env vars to the given string builder.
    pub fn add_env_string(&self, output: &mut String) {
        let cs = self;
        for default_kv in cs.defaults.iter() {
            if let Some(endpoint) = cs.env_map.get(&default_kv.key) {
                output.push_str(KV_COMMENT);
                output.push_str(KV_SPACE_SEPARATOR);
                output.push_str(&endpoint.name);
                output.push_str(ENV_SEPARATOR);
                output.push_str(&endpoint.value);
                output.push_str(KV_NEWLINE);
            }
        }
    }

/// WriteTo writes the string representation of the configuration to the given
    /// builder. When off is true, adds a comment character before the config system
    /// output. It also ignores values when empty and deprecated.
    pub fn write_to(&self, output: &mut String, off: bool) {
        let cs = self;
        cs.add_env_string(output);
        if off {
            output.push_str(KV_COMMENT);
            output.push_str(KV_SPACE_SEPARATOR);
        }
        output.push_str(&cs.sub_sys);
        if cs.target != DEFAULT {
            output.push_str(SUB_SYSTEM_SEPARATOR);
            output.push_str(&cs.target);
        }
        output.push_str(KV_SPACE_SEPARATOR);
        for kv in cs.config.iter() {
            let (dkv, ok) = cs.defaults.lookup_kv(&kv.key);
            if !ok {
                continue;
            }
            // Ignore empty and deprecated values
            if dkv.hidden_if_empty && kv.value == "" {
                continue;
            }
            // Do not need to print if state is on
            if kv.key == ENABLE && kv.value == ENABLE_ON {
                continue;
            }
            output.push_str(&kv.string());
            output.push_str(KV_SPACE_SEPARATOR);
        }

        output.push_str(KV_NEWLINE);
    }
}
