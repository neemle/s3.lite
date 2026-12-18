//! The site group a replicated bucket delete belongs to. It is kept beside the state file, bound to the bytes of the
//! state it was written for, so a delete of an earlier or unknown membership removes nothing.
use crate::prelude::Result;
use crate::{ConfigError, GLOBAL_CONTEXT, ObjectLayer, SrState, get_sha256_hash, read_config, save_config};
use anyhow::anyhow;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{error_matches, get_sr_state_file_path};
use crate::site_replication::sr_state_data::SrStateData;

const SCOPE_FILE: &str = "config/silo/site-replication/scope.json";

#[derive(Default, Serialize, Deserialize)]
struct SrScope {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "StateHash")]
    state_hash: Vec<u8>,
}

fn state_hash(state: &[u8]) -> Vec<u8> {
    let hex = get_sha256_hash(state);
    (0..hex.len() / 2).map(|at| u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).unwrap_or_default()).collect()
}

/// The scope of the site group that `parent` led to: the same on every site of it. Empty without a parent.
fn membership_scope(parent: &str, state: &SrState) -> String {
    if parent.is_empty() {
        return String::new();
    }
    let mut sites: Vec<&str> = state.peers.keys().map(String::as_str).collect();
    sites.sort_unstable();
    get_sha256_hash(format!("{parent}[{}]", sites.join(" ")).as_bytes())
}

/// The scope after the state changes from `old` (of scope `scope`) to `new`: a join starts one, a removal derives one.
fn next_scope(scope: String, old: &SrState, new: &SrState) -> String {
    if new.updated_at != old.updated_at && !new.updated_at.is_zero() && old.peers.len() < new.peers.len() {
        return membership_scope(&new.updated_at.to_rfc3339_nano(), new);
    }
    let same_sites = old.peers.len() == new.peers.len() && old.peers.keys().all(|site| new.peers.contains_key(site));
    if same_sites { scope } else { membership_scope(&scope, new) }
}

impl SiteReplicationSys {
    /// The stored state and its scope; the scope is empty when the two files do not belong together.
    async fn stored_delete_scope(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<(String, SrState)> {
        let stored = read_config(&GLOBAL_CONTEXT, obj_api, &get_sr_state_file_path()).await?;
        let state = serde_json::from_slice::<SrStateData>(&stored)?.sr_state;
        let scope = match read_config(&GLOBAL_CONTEXT, obj_api, SCOPE_FILE).await {
            Ok(document) => serde_json::from_slice::<SrScope>(&document).unwrap_or_default(),
            Err(error) if error_matches(&error, &ConfigError::NotFound) => {
                SrScope { id: membership_scope("legacy", &state), state_hash: state_hash(&stored) }
            }
            Err(error) => return Err(error),
        };
        let bound = scope.state_hash == state_hash(&stored);
        Ok((if bound { scope.id } else { String::new() }, state))
    }

    /// Writes the scope of the state that is about to be saved as `buffer`.
    pub(super) async fn save_delete_scope(&self, obj_api: &Arc<dyn ObjectLayer>, new: &SrState, buffer: &[u8]) -> Result<()> {
        // A first join has no stored state. Any other failure to read stops the save: it must not forget the scope.
        let (scope, old) = match self.stored_delete_scope(obj_api).await {
            Ok(stored) => stored,
            Err(error) if error_matches(&error, &ConfigError::NotFound) => Default::default(),
            Err(error) => return Err(error),
        };
        let document = SrScope { id: next_scope(scope, &old, new), state_hash: state_hash(buffer) };
        save_config(&GLOBAL_CONTEXT, obj_api, SCOPE_FILE, &serde_json::to_vec(&document).unwrap_or_default()).await
    }

    /// The site group a delete of a bucket belongs to now; an error while it is not known.
    pub async fn bucket_delete_scope(&self) -> Result<String> {
        let obj_api = self.object_layer()?;
        let (scope, _) = self.stored_delete_scope(&obj_api).await?;
        if scope.is_empty() {
            return Err(anyhow!("site replication bucket identity is unknown or changed"));
        }
        Ok(scope)
    }
}
