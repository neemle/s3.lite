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
use crate::internal::config::config::register_kvs::{add_missing_keys, sub_sys_defaults};
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::config::Config;

/// The rename and deleted-key tables a config merge applies.
pub(super) struct MergeTables<'a> {
    pub(super) renames: &'a HashMap<String, String>,
    pub(super) deleted: &'a HashMap<String, Vec<String>>,
}

impl MergeTables<'_> {
/// Merges every target of one sub-system of `c` into `cp`.
    pub(super) fn merge_sub_sys(&self, config: &Config, cp: &mut Config, sub_sys0: &str, tgt_kv: &HashMap<String, KVS>) {
        // NOTE: in Go `subSys` is the range variable and the rename below persists across the inner loop
        let mut sub_sys = sub_sys0.to_string();
        for tgt in tgt_kv.keys() {
            let Some((renamed, ckvs)) = self.merge_target(config, cp, &sub_sys, tgt) else {
                continue;
            };
            sub_sys = renamed;
            cp.entry(sub_sys.clone()).or_default().insert(tgt.clone(), ckvs);
        }
    }

/// The merged KVS of one target, with the sub-system name it is stored under (None: the sub-system was
    /// removed, or the server was downgraded, so the target is skipped).
    fn merge_target(&self, config: &Config, cp: &Config, sub_sys: &str, tgt: &str) -> Option<(String, KVS)> {
        let orig = config.get(sub_sys).and_then(|targets| targets.get(tgt)).cloned().unwrap_or_default();
        let mut ckvs = orig.clone();
        add_missing_keys(&mut ckvs, &orig, &sub_sys_defaults(cp, sub_sys));
        let mut name = sub_sys.to_string();
        if !cp.contains_key(sub_sys) {
            let renamed = self.renames.get(sub_sys)?.clone();
            // Copy over settings from previous sub-system to newly renamed sub-system
            add_missing_keys(&mut ckvs, &orig, &sub_sys_defaults(cp, &renamed));
            name = renamed;
        }
        // Delete deprecated keys for subsystem if any
        for key in self.deleted.get(&name).into_iter().flatten() {
            ckvs.delete(key);
        }
        Some((name, ckvs))
    }
}
