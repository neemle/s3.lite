//! The server configuration as it lies on the volume: another server may take the volume over next.

use crate::internal::config;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use serde_json::{Map, Value};

/// Keys this product added. The original server refuses to load a configuration that holds a key it does not know.
const OWN_KEYS: [(&str, &str); 1] = [(config::IDENTITY_LDAP_SUB_SYS, "sts_trusted_proxies")];

/// The bytes to store for the serialised configuration `new`, given the plain bytes stored before:
/// - the settings of sub-systems this server does not have stay as they were;
/// - on a volume of another vendor a key of our own is written only when somebody gave it a value.
pub(crate) fn stored_form(new: Vec<u8>, previous: Option<&[u8]>, vendor: &Vendor) -> Vec<u8> {
    let Ok(Value::Object(mut config)) = serde_json::from_slice::<Value>(&new) else {
        return new;
    };
    let mut changed = keep_unknown_sub_systems(&mut config, previous);
    if !vendor.is_default() {
        changed |= drop_empty_own_keys(&mut config);
    }
    if !changed {
        return new;
    }
    serde_json::to_vec(&config).unwrap_or(new)
}

fn keep_unknown_sub_systems(config: &mut Map<String, Value>, previous: Option<&[u8]>) -> bool {
    let Some(Ok(Value::Object(previous))) = previous.map(serde_json::from_slice::<Value>) else {
        return false;
    };
    let mut changed = false;
    for (sub_sys, targets) in previous {
        // a known or renamed sub-system is the new configuration's to say, also by leaving it out
        if !config::SUB_SYSTEMS.includes(&sub_sys) && !config.contains_key(&sub_sys) {
            config.insert(sub_sys, targets);
            changed = true;
        }
    }
    changed
}

fn drop_empty_own_keys(config: &mut Map<String, Value>) -> bool {
    let mut changed = false;
    for (sub_sys, key) in OWN_KEYS {
        let Some(Value::Object(targets)) = config.get_mut(sub_sys) else {
            continue;
        };
        for kvs in targets.values_mut().filter_map(Value::as_array_mut) {
            let before = kvs.len();
            kvs.retain(|kv| kv["key"].as_str() != Some(key) || kv["value"].as_str() != Some(""));
            changed |= kvs.len() != before;
        }
    }
    changed
}

#[cfg(test)]
#[path = "stored_config_tests.rs"]
mod tests;
