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
use crate::internal::config::config::err_config_not_found::ErrConfigNotFound;
use crate::internal::config::config::register_kvs::{error, errorf};
use crate::internal::config::config::constants_default::{COMMENT, DEFAULT, DEFAULT_KVS, ENABLE, ENABLE_ON, ENV_PREFIX, HELP_SUB_SYS_MAP, KV_SEPARATOR, KV_SPACE_SEPARATOR, SUB_SYSTEMS, SUB_SYSTEMS_SINGLE_TARGETS, SUB_SYSTEM_SEPARATOR};
use crate::internal::config::config::kvs::KVS;

/// Resets every whitespace separated key of `delKeys` in `currKVS` to its default (or drops it without one).
pub(super) fn del_keys_from(mut curr_kvs: KVS, sub_sys: &str, del_keys: &str) -> Result<KVS> {
    let def_kvs = DEFAULT_KVS.read().get(sub_sys).cloned().unwrap_or_default();
    for del_key in del_keys.split_whitespace() {
        let (_, ok) = curr_kvs.lookup(del_key);
        if !ok {
            return Err(error::<ErrConfigNotFound>(format!("key {} doesn't exist", del_key)).into());
        }
        let (def_val, is_def) = def_kvs.lookup(del_key);
        if is_def {
            curr_kvs.set(del_key, &def_val);
        } else {
            curr_kvs.delete(del_key);
        }
    }
    Ok(curr_kvs)
}

/// GetSubSys - extracts subssystem info from given config string
/// Go returns (subSys, inputs, tgt, e error); here the 4th value is Option<error>.
pub fn get_sub_sys(text: &str) -> (String, Vec<String>, String, Option<anyhow::Error>) {
    let mut sub_sys = String::new();
    let mut inputs: Vec<String> = Vec::new();
    let mut tgt = DEFAULT.to_string();
    if text.len() == 0 {
        return (sub_sys, inputs, tgt, Some(errorf("input arguments cannot be empty".to_string()).into()));
    }
    inputs = text.splitn(2, KV_SPACE_SEPARATOR).map(std::string::ToString::to_string).collect();

    let sub_system_value: Vec<String> = inputs[0].splitn(2, SUB_SYSTEM_SEPARATOR).map(std::string::ToString::to_string).collect();
    sub_sys = sub_system_value[0].to_string();
    if !SUB_SYSTEMS.includes(&sub_sys) {
        return (sub_sys, inputs, tgt, Some(errorf(format!("unknown sub-system {}", text)).into()));
    }

    if SUB_SYSTEMS_SINGLE_TARGETS.includes(&sub_system_value[0]) && sub_system_value.len() == 2 {
        return (sub_sys, inputs, tgt, Some(errorf(format!("sub-system '{}' only supports single target", sub_system_value[0])).into()));
    }

    if sub_system_value.len() == 2 {
        tgt = sub_system_value[1].to_string();
    }

    (sub_sys, inputs, tgt, None)
}

/// kvFields - converts an input string of form "k1=v1 k2=v2" into
/// fields of ["k1=v1", "k2=v2"], the tokenization of each `k=v`
/// happens with the right number of input keys, if keys
/// input is empty returned value is empty slice as well.
pub fn kv_fields(input: &str, keys: &[String]) -> Vec<String> {
    let mut value_indexes: Vec<usize> = Vec::with_capacity(keys.len());
    for key in keys.iter() {
        let i = input.find(&format!("{}{}", key, KV_SEPARATOR));
        match i {
            None => continue,
            Some(i) => value_indexes.push(i),
        }
    }

    value_indexes.sort();
    let mut fields: Vec<String> = vec![String::new(); value_indexes.len()];
    for i in 0..value_indexes.len() {
        let j = i + 1;
        if j < value_indexes.len() {
            fields[i] = input[value_indexes[i]..value_indexes[j]].trim().to_string();
        } else {
            fields[i] = input[value_indexes[i]..].trim().to_string();
        }
    }
    fields
}

/// Env vars naming a non-default target of the sub-system, each with the env prefix that matched it.
pub(super) fn env_target_prefixes(sub_sys: &str, def_kvs: &KVS) -> HashMap<String, String> {
    // env:prefix
    let mut filter_map: HashMap<String, String> = HashMap::new();
    for parameter in def_kvs.iter() {
        let env_var_prefix = format!("{}{}", get_env_var_name(sub_sys, DEFAULT, &parameter.key), DEFAULT);
        for k in env::list_all(&env_var_prefix).iter() {
            let tgt_name = k.strip_prefix(&env_var_prefix).unwrap_or(k);
            if tgt_name != "" && filter_map.get(k).is_none_or(|prefix| env_var_prefix.starts_with(prefix)) {
                filter_map.insert(k.clone(), env_var_prefix.clone());
            }
        }
    }
    filter_map
}

/// Errors when an env var of the sub-system is not a known parameter (of the default target, or of a named one).
pub(super) fn check_unknown_env_vars(sub_sys: &str, valid_keys: &[String]) -> Result<()> {
    let sub_sys_env_vars = env::list_all(&format!("{}{}", ENV_PREFIX, sub_sys.to_uppercase()));

    // Set of env vars for the sub-system to validate.
    let mut candidates = set::create_string_set(sub_sys_env_vars);

    // Remove all default target env vars from the candidates set (as they
    // are valid).
    for parameter in valid_keys.iter() {
        candidates.remove_entries(&get_env_var_name(sub_sys, DEFAULT, parameter));
    }

    if !SUB_SYSTEMS_SINGLE_TARGETS.includes(sub_sys) {
        // Validate other env vars for all targets: an env var with a non-empty target is valid.
        for env_var in candidates.to_slice().iter() {
            let has_target = |parameter: &String| {
                let p_env_name = format!("{}{}", get_env_var_name(sub_sys, DEFAULT, parameter), DEFAULT);
                env_var.len() > p_env_name.len() && env_var.starts_with(&p_env_name)
            };
            if valid_keys.iter().any(has_target) {
                candidates.remove_entries(env_var);
            }
        }
    }

    // Whatever remains are invalid env vars - return an error.
    if candidates.to_slice().len() > 0 {
        return Err(errorf(format!("The following environment variables are unknown: {}",
            candidates.to_slice().join(", "))).into());
    }
    Ok(())
}

/// The KVS a `SetKVS` input string sets, with the implicit `enable=on` when the sub-system requires a state.
pub(super) fn parse_set_fields(sub_sys: &str, input: &str, def_for_sub: &KVS) -> Result<KVS> {
    let fields = kv_fields(input, &def_for_sub.key_list());
    if fields.len() == 0 {
        return Err(errorf(format!("sub-system '{}' cannot have empty keys", sub_sys)).into());
    }

    let mut kvs = KVS::default();
    for field in fields.iter() {
        // kvFields starts every field at its "<key>=", so the separator is always present
        let (key, value) = field.split_once(KV_SEPARATOR).unwrap_or((field.as_str(), ""));
        kvs.set(key, &consts::sanitize_value(value));
    }

    let (_, ok) = kvs.lookup(ENABLE);
    // Check if state is required
    let (_, enable_required) = def_for_sub.lookup(ENABLE);
    if !ok && enable_required {
        // implicit state "on" if not specified.
        kvs.set(ENABLE, ENABLE_ON);
    }
    Ok(kvs)
}

/// Sets the keys of `kvs` into `currKVS`, the comment last.
pub(super) fn apply_set_kvs(curr_kvs: &mut KVS, kvs: &KVS) {
    // Skip comment and add it later.
    for kv in kvs.iter().filter(|kv| kv.key != COMMENT) {
        curr_kvs.set(&kv.key, &kv.value);
    }

    let (value, ok) = kvs.lookup(COMMENT);
    if ok {
        curr_kvs.set(COMMENT, &value);
    }
}

/// Errors when a mandatory key of an enabled sub-system is empty.
pub(super) fn check_required_keys(sub_sys: &str, curr_kvs: &KVS, enable_required: bool) -> Result<()> {
    let hkvs = HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default();
    // when enable arg is not required then it is implicit on for the sub-system.
    let enabled = !enable_required || curr_kvs.get_value(ENABLE) == ENABLE_ON;
    for hkv in hkvs.iter() {
        let (value, _) = curr_kvs.lookup(&hkv.key);
        // Return error only if the key is enabled, for state=off let it be empty.
        if value == "" && !hkv.optional && enabled {
            return Err(errorf(format!(
                "'{}' is not optional for '{}' sub-system, please check '{}' documentation",
                hkv.key, sub_sys, sub_sys)).into());
        }
    }
    Ok(())
}

pub fn get_env_var_name(sub_sys: &str, target: &str, parameter: &str) -> String {
    if target == DEFAULT {
        return format!("{}{}{}{}", ENV_PREFIX, sub_sys.to_uppercase(), DEFAULT, parameter.to_uppercase());
    }

    format!("{}{}{}{}{}{}", ENV_PREFIX, sub_sys.to_uppercase(), DEFAULT, parameter.to_uppercase(),
        DEFAULT, target)
}

/// The default value of a parameter, None when the sub-system or the parameter is unknown.
pub(super) fn default_param_value(sub_sys: &str, cfg_param: &str) -> Option<String> {
    let def_kvs = DEFAULT_KVS.read().get(sub_sys).cloned()?;
    let (def_value, is_found) = def_kvs.lookup(cfg_param);
    if is_found {
        return Some(def_value);
    }
    // Comments usually are absent from `defKVS`, so we handle it specially.
    (cfg_param == COMMENT).then(String::new)
}

/// Whether the help of the sub-system marks the parameter as a secret.
pub(super) fn is_secret_param(sub_sys: &str, cfg_param: &str) -> bool {
    let (help_kv, _) = HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default().lookup(cfg_param);
    help_kv.secret
}
