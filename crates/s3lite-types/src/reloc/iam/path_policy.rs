use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use const_format::concatcp;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::iam::constants::{IAM_CONFIG_GROUPS_PREFIX, IAM_CONFIG_POLICIES_PREFIX, IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX, IAM_CONFIG_POLICY_DB_GROUPS_PREFIX, IAM_CONFIG_POLICY_DB_PREFIX, IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX, IAM_CONFIG_POLICY_DB_USERS_PREFIX, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX, IAM_CONFIG_STS_PREFIX, IAM_CONFIG_USERS_PREFIX, IAM_GROUP_MEMBERS_FILE, IAM_IDENTITY_FILE, IAM_POLICY_FILE, REG_USER, STATUS_ENABLED, STS_USER, SVC_USER};
use crate::reloc::iam::user_identity::UserIdentity;
use crate::reloc::iam::group_info::GroupInfo;
use crate::reloc::iam::mapped_policy::MappedPolicy;
use crate::reloc::iam::mapped_policy_map::MappedPolicyMap;
use crate::reloc::iam::policy_doc::PolicyDoc;
use crate::reloc::iam::iam_user_type::IAMUserType;

// cmd::UTCNow: the current time in UTC.
pub(super) fn utc_now() -> Timestamp {
    Timestamp::now()
}

pub fn get_group_info_path(group: &str) -> String {
    path_join(&[IAM_CONFIG_GROUPS_PREFIX, group, IAM_GROUP_MEMBERS_FILE])
}

pub fn get_policy_doc_path(name: &str) -> String {
    path_join(&[IAM_CONFIG_POLICIES_PREFIX, name, IAM_POLICY_FILE])
}

pub fn get_mapped_policy_path(name: &str, user_type: IAMUserType, is_group: bool) -> String {
    if is_group {
        return path_join(&[IAM_CONFIG_POLICY_DB_GROUPS_PREFIX, &(name.to_string() + ".json")]);
    }
    match user_type {
        SVC_USER => path_join(&[IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX, &(name.to_string() + ".json")]),
        STS_USER => path_join(&[IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX, &(name.to_string() + ".json")]),
        _ => path_join(&[IAM_CONFIG_POLICY_DB_USERS_PREFIX, &(name.to_string() + ".json")]),
    }
}

fn go_null_vec<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<String>, D::Error> {
    use serde::Deserialize;
    Option::<Vec<String>>::deserialize(deserializer).map(Option::unwrap_or_default)
}

pub fn new_user_identity(cred: auth::Credentials) -> UserIdentity {
    UserIdentity { version: 1, credentials: cred, updated_at: utc_now(), ..Default::default() }
}

pub fn new_group_info(members: Vec<String>) -> GroupInfo {
    GroupInfo { version: 1, status: STATUS_ENABLED.to_string(), members: members, updated_at: utc_now(), ..Default::default() }
}

// snapshot copies the entries of a concurrent map, so a loop over them may change the map (a live `iter()` holds
// shard locks, and a change of the same map from inside it deadlocks).
pub fn snapshot<K: Clone + Eq + std::hash::Hash, V: Clone>(map: &dashmap::DashMap<K, V>) -> Vec<(K, V)> {
    map.iter().map(|element| (element.key().clone(), element.value().clone())).collect()
}

// mappedPoliciesToMap copies the map of mapped policies to a regular map.
pub fn mapped_policies_to_map(map: &MappedPolicyMap) -> HashMap<String, MappedPolicy> {
    snapshot(map).into_iter().collect()
}

pub fn new_mapped_policy(policy: &str) -> MappedPolicy {
    MappedPolicy { version: 1, policies: policy.to_string(), updated_at: utc_now(), ..Default::default() }
}

pub(in super::super) fn iam_store_is_zero(value: &i64) -> bool {
    *value == 0
}

pub fn new_policy_doc(policy: policy::Policy) -> PolicyDoc {
    let now = utc_now().round(std::time::Duration::from_millis(1));
    PolicyDoc {
        version: 1,
        policy: policy,
        create_date: now.clone(),
        update_date: now,
        ..Default::default()
    }
}

// defaultPolicyDoc - used to wrap a default policy as PolicyDoc.
pub fn default_policy_doc(policy: policy::Policy) -> PolicyDoc {
    PolicyDoc {
        version: 1,
        policy: policy,
        ..Default::default()
    }
}

pub fn get_user_identity_path(user: &str, user_type: IAMUserType) -> String {
    
    let base_path: &str = match user_type {
        SVC_USER => {
            IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX
        }
        STS_USER => {
            IAM_CONFIG_STS_PREFIX
        }
        _ => {
            IAM_CONFIG_USERS_PREFIX
        }
    };
    path_join(&[base_path, user, IAM_IDENTITY_FILE])
}

pub fn iam_mapping_parent_path(path: &str) -> String {
    let trimmed = path.strip_prefix(IAM_CONFIG_POLICY_DB_PREFIX).unwrap_or(path);
    // strings.Cut(t, "/")
    let Some((kind, name)) = trimmed.split_once('/') else {
        return String::new();
    };
    let name = name.strip_suffix(".json").unwrap_or(name);
    match kind {
        "users" | "sts-users" => return get_user_identity_path(name, REG_USER),
        "service-accounts" => return get_user_identity_path(name, SVC_USER),
        "groups" => return get_group_info_path(name),
        _ => {}
    }
    String::new()
}
