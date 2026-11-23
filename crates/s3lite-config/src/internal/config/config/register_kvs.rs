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
use crate::internal::config::config::error_config::ErrorConfig;
use crate::internal::config::config::err_config_generic::ErrConfigGeneric;
use crate::internal::config::config::keys_env::get_sub_sys;
use crate::internal::config::config::constants_default::{COMMENT, DEFAULT, DEFAULT_KVS, DEFAULT_REGION_KVS, DEFAULT_SITE_KVS, HELP_DEPRECATED_SUB_SYS_MAP, HELP_SUB_SYS_MAP, KV_COMMENT, NAME_KEY, REGION_KEY, REGION_NAME, REGION_SUB_SYS, SITE_SUB_SYS, SUB_SYSTEMS, VALID_REGION, VALID_SITE_NAME};
use crate::internal::config::config::kv::KV;
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::config::Config;
use crate::internal::config::config::site::Site;

/// Error creates an error message and wraps
/// it with the error type specified in the type parameter
/// (Go's `format string, vals ...any`: pass the already formatted string)
pub fn error<T: ErrorConfig>(message: String) -> T {
    let mut pt = T::default();
    pt.set_msg(message);
    pt
}

/// Errorf formats an error and returns it as a generic config error
pub fn errorf(message: impl AsRef<str>) -> anyhow::Error {
    anyhow::Error::new(error::<ErrConfigGeneric>(message.as_ref().to_string()))
}

/// RegisterDefaultKVS - this function saves input kvsMap
/// globally, this should be called only once preferably
/// during `init()`.
pub fn register_default_kvs(kvs_map: HashMap<String, KVS>) {
    DEFAULT_KVS.write().extend(kvs_map);
}

/// RegisterHelpSubSys - this function saves
/// input help KVS for each sub-system globally,
/// this function should be called only once
/// preferably in during `init()`.
pub fn register_help_sub_sys(help_kvs_map: HashMap<String, HelpKVS>) {
    HELP_SUB_SYS_MAP.write().extend(help_kvs_map);
}

/// RegisterHelpDeprecatedSubSys - saves input help KVS for deprecated
/// sub-systems globally. Should be called only once at init.
pub fn register_help_deprecated_sub_sys(help_deprecated_kv_map: HashMap<String, HelpKV>) {
    HELP_DEPRECATED_SUB_SYS_MAP.write().extend(help_deprecated_kv_map);
}

/// Go marshals an empty (nil) KVS as `null`, e.g. `"_": null` for `cache`, `credentials`, `heal` in the config
/// and in the healthinfo config; do the same so that both binaries write the same JSON.
pub(super) fn kvs_to_json<S: serde::Serializer>(kvs: &[KV], serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if kvs.is_empty() {
        return serializer.serialize_none();
    }
    serializer.collect_seq(kvs)
}

/// Go marshals a nil KVS as `null` (config.json written by Go has `"_": null` for subsystems without
/// defaults); read it as an empty list.
pub(super) fn kvs_from_json<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<KV>, D::Error> {
    use serde::Deserialize;
    Option::<Vec<KV>>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// Merge environment values with on disk KVS, environment values overrides
/// anything on the disk.
pub fn merge(cfg_kvs: &HashMap<String, KVS>, envname: &str, default_kvs: &KVS) -> HashMap<String, KVS> {
    let mut new_cfg_kvs: HashMap<String, KVS> = HashMap::new();
    for env_entry in env::list_all(envname).iter() {
        let mut tgt = env_entry.strip_prefix(&format!("{}{}", envname, DEFAULT)).unwrap_or(env_entry).to_string();
        if tgt == envname {
            tgt = DEFAULT.to_string();
        }
        new_cfg_kvs.insert(tgt, default_kvs.clone());
    }
    for (k, value) in cfg_kvs.iter() {
        new_cfg_kvs.insert(k.clone(), value.clone());
    }
    new_cfg_kvs
}

/// ParseConfigTargetID - read all targetIDs from reader
pub fn parse_config_target_id(reader: &mut dyn Read) -> Result<HashMap<String, bool>> {
    let mut ids: HashMap<String, bool> = HashMap::new();
    let scanner = std::io::BufReader::new(reader);
    for line in scanner.lines() {
        // Skip any empty lines, or comment like characters
        let text = line?;
        if text == "" || text.starts_with(KV_COMMENT) {
            continue;
        }
        let (_, _, tgt, error) = get_sub_sys(&text);
        if let Some(error) = error {
            return Err(error);
        }
        ids.insert(tgt, true);
    }
    Ok(ids)
}

/// Redacts the non-empty values of a key in every target of a sub-system.
pub(super) fn redact_key(targets: &mut HashMap<String, KVS>, key: &str) {
    for kvs in targets.values_mut() {
        for kv in kvs.iter_mut().filter(|kv| kv.key == key && kv.value.len() > 0) {
            kv.value = "*redacted*".to_string();
        }
    }
}

/// LookupSite - get site related configuration. Loads configuration from legacy
/// region sub-system as well.
pub fn lookup_site(site_kv: &KVS, region_kv: &KVS) -> Result<Site> {
    let mut site = Site::default();
    check_valid_keys(SITE_SUB_SYS, site_kv, &DEFAULT_SITE_KVS, &[])?;
    let region = lookup_region(site_kv, region_kv)?;
    if region != "" {
        if !VALID_REGION.matches(&region) {
            return Err(errorf(format!(
                "region '{}' is invalid, expected simple characters such as [us-east-1, myregion...]",
                region)).into());
        }
        site.region = region;
    }

    let name = env::get_value(ENV_SITE_NAME, &site_kv.get_value(NAME_KEY));
    if name != "" {
        if !VALID_SITE_NAME.matches(&name) {
            return Err(errorf(format!(
                "site name '{}' is invalid, expected simple characters such as [cal-rack0, myname...]",
                name)).into());
        }
        site.name = name;
    }
    Ok(site)
}

/// The region from the environment or the site sub-system, else from the legacy region sub-system.
fn lookup_region(site_kv: &KVS, region_kv: &KVS) -> Result<String> {
    let mut region = env::get_value(ENV_REGION, "");
    if region == "" {
        region = env::get_value(ENV_REGION_NAME, "");
    }
    if region == "" {
        region = env::get_value(ENV_SITE_REGION, &site_kv.get_value(REGION_KEY));
    }
    if region == "" {
        // No region config found in the site-subsystem. So lookup the legacy
        // region sub-system.
        if let Err(error) = check_valid_keys(REGION_SUB_SYS, region_kv, &DEFAULT_REGION_KVS, &[]) {
            // An invalid key was found in the region sub-system.
            // Since the region sub-system cannot be (re)set as it
            // is legacy, we return an error to tell the user to
            // reset the region via the new command.
            return Err(errorf(format!(
                "could not load region from legacy configuration as it was invalid - set the site region and name through the admin API ({})",
                error)).into());
        }

        region = region_kv.get_value(REGION_NAME);
    }
    Ok(region)
}

/// invalidKeyNames returns a comma separated list of the key names in kvs.
///
/// Only names are returned, never values: this list is embedded in errors that
/// are written to the server log and printed by admin clients, and a rejected key may
/// well be carrying a credential.
pub fn invalid_key_names(kvs: &KVS) -> String {
    let mut names: Vec<String> = Vec::with_capacity(kvs.len());
    for kv in kvs.iter() {
        names.push(kv.key.clone());
    }
    names.join(", ")
}

/// CheckValidKeys - checks if inputs KVS has the necessary keys,
/// returns error if it find extra or superfluous keys.
pub fn check_valid_keys(sub_sys: &str, kv: &KVS, valid_kvs: &KVS, deprecated_keys: &[&str]) -> Result<()> {
    let mut nkv = KVS::default();
    for kv in kv.iter() {
        // Comment is a valid key, its also fully optional
        // ignore it since it is a valid key for all
        // sub-systems.
        if kv.key == COMMENT {
            continue;
        }
        let mut skip = false;
        if deprecated_keys.contains(&kv.key.as_str()) {
            skip = true;
        }
        if skip {
            continue;
        }
        let (_, ok) = valid_kvs.lookup(&kv.key);
        if !ok {
            nkv.push(kv.clone());
        }
    }
    if nkv.len() > 0 {
        return Err(errorf(format!(
            "found invalid keys ({}) for '{}' sub-system, reset that sub-system through the admin API to fix invalid keys", invalid_key_names(&nkv), sub_sys)).into());
    }
    Ok(())
}

/// The default KVS of a sub-system in a config (empty when the sub-system is absent).
pub(super) fn sub_sys_defaults(config: &Config, sub_sys: &str) -> KVS {
    config.get(sub_sys).and_then(|targets| targets.get(DEFAULT)).cloned().unwrap_or_default()
}

/// Sets every key of `defaults` that `orig` does not carry into `kvs`.
pub(super) fn add_missing_keys(kvs: &mut KVS, orig: &KVS, defaults: &KVS) {
    for kv in defaults.iter() {
        let (_, ok) = orig.lookup(&kv.key);
        if !ok {
            kvs.set(&kv.key, &kv.value);
        }
    }
}

/// New - initialize a new server config.
pub fn new() -> Config {
    let defaults = DEFAULT_KVS.read();
    Config(
        SUB_SYSTEMS
            .to_slice()
            .into_iter()
            .map(|sub_sys| {
                let kvs = defaults.get(&sub_sys).cloned().unwrap_or_default();
                (sub_sys, HashMap::from([(DEFAULT.to_string(), kvs)]))
            })
            .collect(),
    )
}

/// Sets every key of `defaults` that `kvs` does not carry yet.
pub(super) fn fill_defaults(kvs: &mut KVS, defaults: &KVS) {
    for dkv in defaults.iter() {
        let (_, ok) = kvs.lookup(&dkv.key);
        if !ok {
            kvs.set(&dkv.key, &dkv.value);
        }
    }
}
