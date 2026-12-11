//! The server configuration as it lies on a volume of another vendor: its server may take the volume over next.

use crate::internal::config;
use anyhow::{Context as _, Result};
use serde_json::{Map, Value};

/// Keys this product added. The original server refuses to load a configuration that holds a key it does not know.
const OWN_KEYS: [(&str, &str); 1] = [(config::IDENTITY_LDAP_SUB_SYS, "sts_trusted_proxies")];

/// The bytes to store for the serialised configuration `new`, given the plain bytes stored before (an error when those are no
/// configuration: what they hold must not be overwritten unseen):
/// - the settings of sub-systems this server does not have stay as they were;
/// - a key of our own is written only when somebody gave it a value.
pub(crate) fn stored_form(new: Vec<u8>, previous: &[u8]) -> Result<Vec<u8>> {
    let Value::Object(previous) = serde_json::from_slice::<Value>(previous).context("the stored configuration cannot be read")? else {
        anyhow::bail!("the stored configuration is not a configuration");
    };
    let Ok(Value::Object(mut config)) = serde_json::from_slice::<Value>(&new) else {
        return Ok(new);
    };
    let mut changed = keep_unknown_sub_systems(&mut config, previous);
    changed |= drop_empty_own_keys(&mut config);
    if !changed {
        return Ok(new);
    }
    Ok(serde_json::to_vec(&config).unwrap_or(new))
}

fn keep_unknown_sub_systems(config: &mut Map<String, Value>, previous: Map<String, Value>) -> bool {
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
