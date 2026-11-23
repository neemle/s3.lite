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
use crate::internal::config::config::register_kvs::{check_valid_keys, error, errorf, fill_defaults, invalid_key_names, merge, new, redact_key};
use crate::internal::config::config::keys_env::{apply_set_kvs, check_required_keys, check_unknown_env_vars, del_keys_from, env_target_prefixes, get_sub_sys, parse_set_fields};
use crate::internal::config::config::constants_default::{COMMENT, DEFAULT, DEFAULT_KVS, DELETED_SUB_SYS_KEYS, EMPTY_KVS, EMPTY_SUBSYS, ENABLE, HELP_SUB_SYS_MAP, KV_COMMENT, RENAMED_SUBSYS, SUB_SYSTEMS, SUB_SYSTEMS_DYNAMIC, SUB_SYSTEMS_SINGLE_TARGETS};
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::merge_tables::MergeTables;

/// Config - s3.lite server config structure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Config(pub HashMap<String, HashMap<String, KVS>>);

impl std::ops::Deref for Config {
    type Target = HashMap<String, HashMap<String, KVS>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Config {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Config {
/// Go `c[subSys][tgt]`: reading a missing sub-system or target of a Go map yields the zero value (nil map /
    /// nil KVS), whereas indexing a Rust HashMap panics. `config reset <subsys>` deletes the `_` target.
    pub fn kv(&self, sub_sys: &str, tgt: &str) -> &KVS {
        self.0.get(sub_sys).and_then(|targets| targets.get(tgt)).unwrap_or(&EMPTY_KVS)
    }

/// Go `c[subSys]` (nil map when absent).
    pub fn sub(&self, sub_sys: &str) -> &HashMap<String, KVS> {
        self.0.get(sub_sys).unwrap_or(&EMPTY_SUBSYS)
    }

/// DelFrom - deletes all keys in the input reader.
    pub fn del_from(&mut self, reader: &mut dyn Read) -> Result<()> {
        let scanner = std::io::BufReader::new(reader);
        for line in scanner.lines() {
            // Skip any empty lines, or comment like characters
            let text = line?;
            if text == "" || text.starts_with(KV_COMMENT) {
                continue;
            }
            self.del_kvs(&text)?;
        }
        Ok(())
    }
}

impl Config {
/// ReadConfig - read content from input and write into c.
    /// Returns whether all parameters were dynamic.
    pub fn read_config(&mut self, reader: &mut dyn Read) -> Result<bool> {
        let scanner = std::io::BufReader::new(reader);
        let mut dyn_only = true;
        for line in scanner.lines() {
            // Skip any empty lines, or comment like characters
            let text = line?;
            if text == "" || text.starts_with(KV_COMMENT) {
                continue;
            }
            let dynamic = {
                let dk = DEFAULT_KVS.read();
                self.set_kvs(&text, &dk)?
            };
            dyn_only = dyn_only && dynamic;
        }
        Ok(dyn_only)
    }

/// RedactSensitiveInfo - removes sensitive information
    /// like urls and credentials from the configuration
    pub fn redact_sensitive_info(&self) -> Config {
        let mut nc = self.duplicate();

        let help = HELP_SUB_SYS_MAP.read();
        for (config_name, config_vals) in nc.0.iter_mut() {
            let Some(hkvs) = help.get(config_name) else {
                continue;
            };
            for help_kv in hkvs.iter().filter(|help_kv| help_kv.sensitive) {
                redact_key(config_vals, &help_kv.key);
            }
        }

        nc
    }
}

impl Config {
/// Merge - merges a new config with all the
    /// missing values for default configs,
    /// returns a config.
    pub fn merge(&self) -> Config {
        self.merge_with(&RENAMED_SUBSYS, &DELETED_SUB_SYS_KEYS)
    }

/// MergeWith - Merge with explicit rename and deleted-key tables (the tables of this release are
    /// `renamedSubsys` and `deletedSubSysKeys`).
    pub fn merge_with(&self, renames: &HashMap<String, String>, deleted_keys: &HashMap<String, Vec<String>>) -> Config {
        let tables = MergeTables { renames, deleted: deleted_keys };
        let mut cp = new();
        for (sub_sys, tgt_kv) in self.iter() {
            tables.merge_sub_sys(self, &mut cp, sub_sys, tgt_kv);
        }

        cp
    }
}

impl Config {
/// DelKVS - delete a specific key.
    pub fn del_kvs(&mut self, text: &str) -> Result<()> {
        let config = self;
        let (sub_sys, inputs, tgt, err) = get_sub_sys(text);
        if let Some(err) = err {
            if !SUB_SYSTEMS.includes(&sub_sys) && inputs.len() == 1 {
                // Unknown sub-system found try to remove it anyways.
                config.remove(&sub_sys);
                return Ok(());
            }
            return Err(err);
        }

        let ck = match config.get(&sub_sys).and_then(|targets| targets.get(&tgt)) {
            Some(ck) => ck.clone(),
            None => {
                return Err(error::<ErrConfigNotFound>(format!("sub-system {}:{} already deleted or does not exist", sub_sys, tgt)).into());
            }
        };

        if inputs.len() == 2 {
            let curr_kvs = del_keys_from(ck.duplicate(), &sub_sys, &inputs[1])?;
            config.entry(sub_sys).or_default().insert(tgt, curr_kvs);
        } else {
            config.entry(sub_sys).or_default().remove(&tgt);
        }
        Ok(())
    }

/// Clone - clones a config map entirely.
    pub fn duplicate(&self) -> Config {
        let mut copy = new();
        for (sub_sys, targets) in self.iter() {
            copy.insert(sub_sys.clone(), targets.clone());
        }
        copy
    }
}

impl Config {
/// SetKVS - set specific key values per sub-system.
    pub fn set_kvs(&mut self, text: &str, default_kvs: &HashMap<String, KVS>) -> Result<bool> {
        let (sub_sys, inputs, tgt, error) = get_sub_sys(text);
        if let Some(error) = error {
            return Err(error);
        }
        if inputs.len() < 2 {
            return Err(errorf(format!("sub-system '{}' must have key", sub_sys)).into());
        }

        let dynamic = SUB_SYSTEMS_DYNAMIC.includes(&sub_sys);

        let def_for_sub = default_kvs.get(&sub_sys).cloned().unwrap_or_default();
        let kvs = parse_set_fields(&sub_sys, &inputs[1], &def_for_sub)?;
        let (_, enable_required) = def_for_sub.lookup(ENABLE);

        let mut curr_kvs = match self.get(&sub_sys).and_then(|targets| targets.get(&tgt)) {
            None => def_for_sub.duplicate(),
            Some(ck) => {
                let mut curr_kvs = ck.duplicate();
                fill_defaults(&mut curr_kvs, &def_for_sub);
                curr_kvs
            }
        };
        apply_set_kvs(&mut curr_kvs, &kvs);
        check_required_keys(&sub_sys, &curr_kvs, enable_required)?;
        self.entry(sub_sys).or_default().insert(tgt, curr_kvs);
        Ok(dynamic)
    }

/// CheckValidKeys - checks if the config parameters for the given subsystem and
    /// target are valid. It checks both the configuration store as well as
    /// environment variables.
    pub fn check_valid_keys(&self, sub_sys: &str, deprecated_keys: &[String]) -> Result<()> {
        let def_kvs = match DEFAULT_KVS.read().get(sub_sys) {
            Some(defaults) => defaults.clone(),
            None => return Err(errorf(format!("Subsystem {} does not exist", sub_sys)).into()),
        };

        // Make a list of valid keys for the subsystem including the `comment`
        // key.
        let mut valid_keys: Vec<String> = Vec::with_capacity(def_kvs.len() + 1);
        for parameter in def_kvs.iter() {
            valid_keys.push(parameter.key.clone());
        }
        valid_keys.push(COMMENT.to_string());

        check_unknown_env_vars(sub_sys, &valid_keys)?;

        let mut valid_keys_set = set::create_string_set(valid_keys.clone());
        valid_keys_set = valid_keys_set.difference(set::create_string_set(deprecated_keys.to_vec()));
        for (tgt, kvs) in self.get(sub_sys).into_iter().flatten() {
            let mut invalid_kv = KVS::default();
            for kv in kvs.iter().filter(|kv| !valid_keys_set.includes(&kv.key)) {
                invalid_kv.push(kv.clone());
            }
            if invalid_kv.len() > 0 {
                return Err(errorf(format!(
                    concat!(
                        "found invalid keys ({}) for '{}:{}' sub-system, ",
                        "reset that sub-system through the admin API to fix invalid keys"
                    ),
                    invalid_key_names(&invalid_kv), sub_sys, tgt)).into());
            }
        }
        Ok(())
    }

/// GetAvailableTargets - returns a list of targets configured for the given
    /// subsystem (whether they are enabled or not). A target could be configured via
    /// environment variables or via the configuration store. The default target is
    /// `_` and is always returned. The result is sorted so that the default target
    /// is the first one and the remaining entries are sorted in ascending order.
    pub fn get_available_targets(&self, sub_sys: &str) -> Result<Vec<String>> {
        if SUB_SYSTEMS_SINGLE_TARGETS.includes(sub_sys) {
            return Ok(vec![DEFAULT.to_string()]);
        }

        let def_kvs = match DEFAULT_KVS.read().get(sub_sys) {
            Some(defaults) => defaults.clone(),
            None => return Err(errorf(format!("Subsystem {} does not exist", sub_sys)).into()),
        };

        let mut seen = set::new_string_set();

        // Add all targets that are configured in the config store.
        for k in self.get(sub_sys).into_iter().flat_map(|kvs_map| kvs_map.keys()) {
            seen.add_entry(k);
        }

        // Add targets that are configured via environment variables.
        for (k, value) in env_target_prefixes(sub_sys, &def_kvs).iter() {
            seen.add_entry(k.strip_prefix(value.as_str()).unwrap_or(k));
        }

        seen.remove_entries(DEFAULT);
        let mut targets = seen.to_slice();
        targets.sort();
        targets.insert(0, DEFAULT.to_string());

        Ok(targets)
    }
}
