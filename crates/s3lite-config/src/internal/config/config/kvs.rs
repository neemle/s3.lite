use crate::internal::config::config::register_kvs::kvs_from_json;
use crate::internal::config::config::register_kvs::kvs_to_json;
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
use crate::internal::config::config::constants_default::KV_SPACE_SEPARATOR;
use crate::internal::config::config::kv::KV;

/// KVS - is a shorthand for some wrapper functions
/// to operate on list of key values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KVS(#[serde(deserialize_with = "kvs_from_json", serialize_with = "kvs_to_json")] pub Vec<KV>);

impl std::ops::Deref for KVS {
    type Target = Vec<KV>;
    fn deref(&self) -> &Vec<KV> {
        &self.0
    }
}

impl std::ops::DerefMut for KVS {
    fn deref_mut(&mut self) -> &mut Vec<KV> {
        &mut self.0
    }
}

impl KVS {
/// Empty - return if kv is empty
    pub fn empty(&self) -> bool {
        self.0.len() == 0
    }

/// Clone - returns a copy of the KVS
    pub fn duplicate(&self) -> KVS {
        KVS(self.0.clone())
    }

/// GetWithDefault - returns default value if key not set
    pub fn get_with_default(&self, key: &str, default_kvs: &KVS) -> String {
        let value = self.get_value(key);
        if value.len() == 0 {
            return default_kvs.get_value(key);
        }
        value
    }

/// Keys returns the list of keys for the current KVS
    pub fn key_list(&self) -> Vec<String> {
        let kvs = &self.0;
        let mut keys: Vec<String> = vec![String::new(); kvs.len()];
        let mut found_comment = false;
        for i in 0..kvs.len() {
            if kvs[i].key == consts::COMMENT_KEY {
                found_comment = true;
            }
            keys[i] = kvs[i].key.clone();
        }
        // Comment KV not found, add it explicitly.
        if !found_comment {
            keys.push(consts::COMMENT_KEY.to_string());
        }
        keys
    }

pub fn string(&self) -> String {
        let mut text = String::new();
        for kv in self.0.iter() {
            text.push_str(&kv.string());
            text.push_str(KV_SPACE_SEPARATOR);
        }
        text
    }

/// Set sets a value, if not sets a default value.
    pub fn set(&mut self, key: &str, value: &str) {
        for i in 0..self.0.len() {
            if self.0[i].key == key {
                self.0[i] = KV {
                    key: key.to_string(),
                    value: value.to_string(),
                    ..Default::default()
                };
                return;
            }
        }
        self.0.push(KV {
            key: key.to_string(),
            value: value.to_string(),
            ..Default::default()
        });
    }

/// Get - returns the value of a key, if not found returns empty.
    pub fn get_value(&self, key: &str) -> String {
        let (value, ok) = self.lookup(key);
        if ok {
            return value;
        }
        String::new()
    }

/// Delete - deletes the key if present from the KV list.
    pub fn delete(&mut self, key: &str) {
        for i in 0..self.0.len() {
            if self.0[i].key == key {
                self.0.remove(i);
                return;
            }
        }
    }

/// LookupKV returns the KV by its key
    pub fn lookup_kv(&self, key: &str) -> (KV, bool) {
        for kv in self.0.iter() {
            if kv.key == key {
                return (kv.clone(), true);
            }
        }
        (KV::default(), false)
    }

/// Lookup - lookup a key in a list of KVS
    pub fn lookup(&self, key: &str) -> (String, bool) {
        for kv in self.0.iter() {
            if kv.key == key {
                return (kv.value.clone(), true);
            }
        }
        (String::new(), false)
    }
}

impl std::fmt::Display for KVS {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
