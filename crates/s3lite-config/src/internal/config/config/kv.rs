use serde::{Deserialize, Serialize};
use crate::consts;
use crate::internal::config::config::constants_default::{KV_DOUBLE_QUOTE, KV_SEPARATOR};

#[cfg(test)]
#[path = "kv_tests.rs"]
mod tests;

/// KV - is a shorthand of each key value.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KV {
    #[serde(rename = "key", default)]
    pub key: String,
    #[serde(rename = "value", default)]
    pub value: String,

    #[serde(skip)]
    pub hidden_if_empty: bool,
}

impl std::fmt::Debug for KV {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = if self.key == "lookup_bind_password" { "*redacted*" } else { &self.value };
        f.debug_struct("KV")
            .field("key", &self.key)
            .field("value", &value)
            .field("hidden_if_empty", &self.hidden_if_empty)
            .finish()
    }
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
