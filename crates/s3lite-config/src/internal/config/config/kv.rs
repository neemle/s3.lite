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
use crate::internal::config::config::constants_default::{KV_DOUBLE_QUOTE, KV_SEPARATOR};

/// KV - is a shorthand of each key value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KV {
    #[serde(rename = "key", default)]
    pub key: String,
    #[serde(rename = "value", default)]
    pub value: String,

    #[serde(skip)]
    pub hidden_if_empty: bool,
}

impl KV {
pub fn string(&self) -> String {
        let kv = self;
        let mut text = String::new();
        text.push_str(&kv.key);
        text.push_str(KV_SEPARATOR);
        let spc = consts::has_space(&kv.value);
        if spc {
            text.push_str(KV_DOUBLE_QUOTE);
        }
        text.push_str(&kv.value);
        if spc {
            text.push_str(KV_DOUBLE_QUOTE);
        }
        text
    }
}

impl std::fmt::Display for KV {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
