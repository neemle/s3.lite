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
use crate::internal::config::config::register_kvs::errorf;
use crate::internal::config::config::keys_env::{default_param_value, get_env_var_name, is_secret_param};
use crate::internal::config::config::constants_default::{COMMENT, DEFAULT, DEFAULT_KVS, HELP_SUB_SYS_MAP};
use crate::internal::config::config::constants_resolvable::{RESOLVABLE_SUBSYSTEMS, VALUE_SOURCE_ABSENT, VALUE_SOURCE_CFG, VALUE_SOURCE_DEF, VALUE_SOURCE_ENV};
use crate::internal::config::config::kv::KV;
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::config::Config;
use crate::internal::config::config::value_source::ValueSource;
use crate::internal::config::config::param_key::ParamKey;
use crate::internal::config::config::kv_src::KVSrc;
use crate::internal::config::config::env_pair::EnvPair;
use crate::internal::config::config::subsys_info::SubsysInfo;

impl Config {
/// ResolveConfigParam returns the effective value of a configuration parameter,
    /// within a subsystem and subsystem target. The effective value is, in order of
    /// decreasing precedence:
    ///
    /// 1. the value of the corresponding environment variable if set,
    /// 2. the value of the parameter in the config store if set,
    /// 3. the default value,
    ///
    /// This function only works for a subset of sub-systems, others return
    /// `ValueSourceAbsent`. FIXME: some parameters have custom environment
    /// variables for which support needs to be added.
    ///
    /// When redactSecrets is true, the returned value is empty if the configuration
    /// parameter is a secret, and the returned isRedacted flag is set.
    pub fn resolve_config_param(&self, sub_sys: &str, target: &str, cfg_param: &str, redact_secrets: bool,
    ) -> (String, ValueSource, bool) {
        // Initially only support OpenID
        if !RESOLVABLE_SUBSYSTEMS.includes(sub_sys) {
            return (String::new(), VALUE_SOURCE_ABSENT, false);
        }
        // Check if config param requested is valid.
        let Some(def_value) = default_param_value(sub_sys, cfg_param) else {
            return (String::new(), VALUE_SOURCE_ABSENT, false);
        };
        let target = if target == "" { DEFAULT } else { target };
        let (value, cs) = self.lookup_param(&ParamKey { sub_sys, target, cfg_param }, def_value);
        // If the configuration parameter is a secret, make sure to redact it when we return.
        if redact_secrets && is_secret_param(sub_sys, cfg_param) {
            return (String::new(), cs, true);
        }
        (value, cs, false)
    }

/// The value of a parameter and where it comes from: its env var, the config store, or the default.
    pub(super) fn lookup_param(&self, key: &ParamKey, def_value: String) -> (String, ValueSource) {
        // Lookup Env var.
        let value = env::get_value(&get_env_var_name(key.sub_sys, key.target, key.cfg_param), "");
        if value != "" {
            return (value, VALUE_SOURCE_ENV);
        }

        // Lookup config store.
        if let Some(sub_sys_store) = self.get(key.sub_sys)
            && let Some(kvs) = sub_sys_store.get(key.target)
        {
            let (value, ok) = kvs.lookup(key.cfg_param);
            if ok {
                return (value, VALUE_SOURCE_CFG);
            }
        }

        // Return the default value.
        (def_value, VALUE_SOURCE_DEF)
    }
}

impl Config {
/// GetResolvedConfigParams returns all applicable config parameters with their
    /// value sources.
    pub fn get_resolved_config_params(&self, sub_sys: &str, target: &str, redact_secrets: bool) -> Result<Vec<KVSrc>> {
        let config = self;
        if !RESOLVABLE_SUBSYSTEMS.includes(sub_sys) {
            return Err(errorf(format!("unsupported subsystem: {}", sub_sys)).into());
        }

        // Check if config param requested is valid.
        let def_kvs = match DEFAULT_KVS.read().get(sub_sys) {
            Some(defaults) => defaults.clone(),
            None => return Err(errorf(format!("unknown subsystem: {}", sub_sys)).into()),
        };

        let mut rows: Vec<KVSrc> = Vec::with_capacity(def_kvs.len() + 1);
        for kv in def_kvs.iter() {
            let (value, vs, is_redacted) = config.resolve_config_param(sub_sys, target, &kv.key, redact_secrets);
            if redact_secrets && is_redacted {
                // Skip adding redacted secrets to the output.
                continue;
            }
            // Fix `vs` when default.
            let src = if value == kv.value { VALUE_SOURCE_DEF } else { vs };
            rows.push(KVSrc { key: kv.key.clone(), value, src });
        }

        // Add the comment key as well if non-empty (and comments are never
        // redacted).
        let (value, vs, _) = config.resolve_config_param(sub_sys, target, COMMENT, redact_secrets);
        if vs != VALUE_SOURCE_DEF {
            rows.push(KVSrc {
                key: COMMENT.to_string(),
                value,
                src: vs,
            });
        }

        Ok(rows)
    }

/// getTargetKVS returns configuration KVs for the given subsystem and target. It
    /// does not return any secrets in the configuration values when `redactSecrets`
    /// is set.
    pub(crate) fn get_target_kvs(&self, sub_sys: &str, target: &str, redact_secrets: bool) -> KVS {
        let config = self;
        let Some(store) = config.get(sub_sys) else {
            return KVS::default();
        };

        // Lookup will succeed, because this function only works with valid subSys
        // values.
        let empty = KVS::default();
        let target_kvs = store.get(target).unwrap_or(&empty);
        let mut result_kvs: Vec<KV> = Vec::with_capacity(target_kvs.len());
        let hkvs = HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default();
        for kv in target_kvs.iter() {
            let (hkv, _) = hkvs.lookup(&kv.key);
            if hkv.secret && redact_secrets && kv.value != "" {
                // Skip returning secrets.
                continue;
                // clonedKV := kv
                // clonedKV.Value = redactedSecret
                // resultKVS = append(resultKVS, clonedKV)
            }
            result_kvs.push(kv.clone());
        }

        KVS(result_kvs)
    }

/// getTargetEnvs returns configured environment variable settings for the given
    /// subsystem and target.
    pub(crate) fn get_target_envs(&self, sub_sys: &str, target: &str, def_kvs: &KVS, redact_secrets: bool) -> HashMap<String, EnvPair> {
        let hkvs = HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default();
        let mut env_map: HashMap<String, EnvPair> = HashMap::new();

        // Add all env vars that are set.
        for kv in def_kvs.iter() {
            let env_name = get_env_var_name(sub_sys, target, &kv.key);
            let value = env::get_value(&env_name, "");
            if value == "" {
                continue;
            }
            let (hkv, _) = hkvs.lookup(&kv.key);
            if hkv.secret && redact_secrets {
                // Skip adding any secret to the returned value.
                continue;
            }
            env_map.insert(kv.key.clone(), EnvPair { name: env_name, value });
        }
        env_map
    }
}

impl Config {
/// GetSubsysInfo returns `SubsysInfo`s for all targets for the subsystem, when
    /// target is empty. Otherwise returns `SubsysInfo` for the desired target only.
    /// To request the default target only, target must be set to `Default`.
    pub fn get_subsys_info(&self, sub_sys: &str, target: &str, redact_secrets: bool) -> Result<Vec<SubsysInfo>> {
        let config = self;
        // Check if config param requested is valid.
        let def_kvs1 = match DEFAULT_KVS.read().get(sub_sys) {
            Some(defaults) => defaults.clone(),
            None => return Err(errorf(format!("unknown subsystem: {}", sub_sys)).into()),
        };

        // the defaults of the sub-system were found above, so its targets can be listed
        let mut targets = config.get_available_targets(sub_sys).unwrap_or_default();

        if target != "" {
            let found = targets.iter().any(|candidate| candidate == target);
            if !found {
                return Err(errorf(format!("there is no target `{}` for subsystem `{}`", target, sub_sys)).into());
            }
            targets = vec![target.to_string()];
        }

        // The `Comment` configuration variable is optional but is available to be
        // set for all sub-systems. It is not present in the `DefaultKVS` map's
        // values. To enable fetching a configured comment value from the
        // environment we add it to the list of default keys for the subsystem.
        let mut def_kvs: Vec<KV> = Vec::with_capacity(def_kvs1.len() + 1);
        def_kvs.extend(def_kvs1.iter().cloned());
        def_kvs.push(KV { key: COMMENT.to_string(), ..Default::default() });
        let def_kvs = KVS(def_kvs);

        let mut infos: Vec<SubsysInfo> = Vec::with_capacity(targets.len());
        for target in targets.iter() {
            infos.push(SubsysInfo {
                sub_sys: sub_sys.to_string(),
                target: target.clone(),
                defaults: def_kvs.clone(),
                config: config.get_target_kvs(sub_sys, target, redact_secrets),
                env_map: config.get_target_envs(sub_sys, target, &def_kvs, redact_secrets),
            });
        }

        Ok(infos)
    }
}
