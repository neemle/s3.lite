//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use const_format::concatcp;
use parking_lot::RwLock as PLRwLock;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// `cmd::config::sysConfigPrefix` (not part of this crate yet): the config prefix inside the meta bucket.
const SYS_CONFIG_PREFIX: &str = "config";

// cmd::UTCNow: the current time in UTC.
fn utc_now() -> Timestamp {
    Timestamp::now()
}

#[derive(Default, Clone)]
pub struct IamWatchEvent {
    pub is_created: bool, // !isCreated implies a delete event.
    pub key_path: String,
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

// Go time.Time / nil slice spellings for the persisted IAM documents: an unset time is written as
// 0001-01-01T00:00:00Z (the port keeps the Unix epoch internally, see vendor::time::go_json) and a nil
// slice is read from `null`.
mod go_time_map {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct W(#[serde(with = "s3lite_time::go_json")] Timestamp);

    pub fn serialize<S: Serializer>(map: &HashMap<String, Timestamp>, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut sorted: Vec<(&String, &Timestamp)> = map.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0)); // encoding/json sorts map keys
        let mut out = s.serialize_map(Some(sorted.len()))?;
        for (k, v) in sorted {
            out.serialize_entry(k, &W(*v))?;
        }
        out.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<HashMap<String, Timestamp>, D::Error> {
        let m: Option<HashMap<String, W>> = Option::deserialize(deserializer)?;
        Ok(m.unwrap_or_default().into_iter().map(|(k, v)| (k, v.0)).collect())
    }
}

fn go_null_vec<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<String>, D::Error> {
    use serde::Deserialize;
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

// UserIdentity represents a user's secret key and their status
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct UserIdentity {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub revoked_before: Timestamp,
    #[serde(rename = "expiresAt", default, with = "s3lite_time::go_json")]
    pub expires_at: Timestamp,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "credentials", default)]
    pub credentials: auth::Credentials,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}

pub fn new_user_identity(cred: auth::Credentials) -> UserIdentity {
    UserIdentity { version: 1, credentials: cred, updated_at: utc_now(), ..Default::default() }
}

// GroupInfo contains info about a group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct GroupInfo {
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub revoked_before: Timestamp,
    #[serde(rename = "memberGrants", default, skip_serializing_if = "HashMap::is_empty", with = "go_time_map")]
    pub member_grants: HashMap<String, Timestamp>,
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "status", default)]
    pub status: String,
    #[serde(rename = "members", default, deserialize_with = "go_null_vec")]
    pub members: Vec<String>,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}

pub fn new_group_info(members: Vec<String>) -> GroupInfo {
    GroupInfo { version: 1, status: STATUS_ENABLED.to_string(), members: members, updated_at: utc_now(), ..Default::default() }
}

// MappedPolicy represents a policy name mapped to a user or group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct MappedPolicy {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "policy", default)]
    pub policies: String,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}

// The concurrent map of the policy names mapped to users, STS accounts or groups.
pub type MappedPolicyMap = dashmap::DashMap<String, MappedPolicy>;

// snapshot copies the entries of a concurrent map, so a loop over them may change the map (a live `iter()` holds
// shard locks, and a change of the same map from inside it deadlocks).
pub fn snapshot<K: Clone + Eq + std::hash::Hash, V: Clone>(m: &dashmap::DashMap<K, V>) -> Vec<(K, V)> {
    m.iter().map(|e| (e.key().clone(), e.value().clone())).collect()
}

// mappedPoliciesToMap copies the map of mapped policies to a regular map.
pub fn mapped_policies_to_map(m: &MappedPolicyMap) -> HashMap<String, MappedPolicy> {
    snapshot(m).into_iter().collect()
}

impl MappedPolicy {
    // converts a mapped policy into a slice of distinct policies
    pub fn to_slice(&self) -> Vec<String> {
        let mut policies: Vec<String> = Vec::new();
        for policy in self.policies.split(',') {
            if policy.trim() == "" {
                continue;
            }
            policies.push(policy.to_string());
        }
        policies
    }

    pub fn policy_set(&self) -> set::StringSet {
        set::create_string_set(self.to_slice())
    }
}

pub fn new_mapped_policy(policy: &str) -> MappedPolicy {
    MappedPolicy { version: 1, policies: policy.to_string(), updated_at: utc_now(), ..Default::default() }
}

// PolicyDoc represents an IAM policy with some metadata.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct PolicyDoc {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "Version", default, skip_serializing_if = "iam_store_is_zero")] // json:",omitempty"
    pub version: i64,
    #[serde(rename = "Policy", default)]
    pub policy: policy::Policy,
    #[serde(rename = "CreateDate", default, with = "s3lite_time::go_json")]
    pub create_date: Timestamp,
    #[serde(rename = "UpdateDate", default, with = "s3lite_time::go_json")]
    pub update_date: Timestamp,
}

pub(super) fn iam_store_is_zero(v: &i64) -> bool {
    *v == 0
}

pub fn new_policy_doc(p: policy::Policy) -> PolicyDoc {
    let now = utc_now().round(std::time::Duration::from_millis(1));
    PolicyDoc {
        version: 1,
        policy: p,
        create_date: now.clone(),
        update_date: now,
        ..Default::default()
    }
}

// defaultPolicyDoc - used to wrap a default policy as PolicyDoc.
pub fn default_policy_doc(p: policy::Policy) -> PolicyDoc {
    PolicyDoc {
        version: 1,
        policy: p,
        ..Default::default()
    }
}

impl PolicyDoc {
    pub fn update(&mut self, p: policy::Policy) {
        let now = utc_now().round(std::time::Duration::from_millis(1));
        self.update_date = now.clone();
        if self.create_date.is_zero() {
            self.create_date = now;
        }
        self.policy = p;
    }

    // parseJSON parses both the old and the new format for storing policy
    // definitions.
    //
    // The on-disk format of policy definitions has changed (around early 12/2021)
    // from policy.Policy to PolicyDoc. To avoid a migration, loading supports
    // both the old and the new formats.
    pub fn parse_json(&mut self, data: &[u8]) -> Result<()> {
        // json := jsoniter.ConfigCompatibleWithStandardLibrary
        let mut doc = PolicyDoc::default();
        match serde_json::from_slice::<PolicyDoc>(data) {
            Err(error) => {
                match serde_json::from_slice::<policy::Policy>(data) {
                    Err(_err2) => {
                        // Just return the first error.
                        return Err(error.into());
                    }
                    Ok(p) => {
                        doc.policy = p;
                    }
                }
                self.policy = doc.policy;
                Ok(())
            }
            Ok(d) => {
                *self = d;
                Ok(())
            }
        }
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

// IAM configuration directory.
pub const IAM_CONFIG_PREFIX: &str = concatcp!(SYS_CONFIG_PREFIX, "/iam");

// IAM users directory.
pub const IAM_CONFIG_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/users/");

// IAM service accounts directory.
pub const IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/service-accounts/");

// IAM groups directory.
pub const IAM_CONFIG_GROUPS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/groups/");

// IAM policies directory.
pub const IAM_CONFIG_POLICIES_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/policies/");

// IAM sts directory.
pub const IAM_CONFIG_STS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/sts/");

// IAM Policy DB prefixes.
pub const IAM_CONFIG_POLICY_DB_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/policydb/");
pub const IAM_CONFIG_POLICY_DB_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "users/");
pub const IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "sts-users/");
pub const IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "service-accounts/");
pub const IAM_CONFIG_POLICY_DB_GROUPS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "groups/");

// IAM identity file which captures identity credentials.
pub const IAM_IDENTITY_FILE: &str = "identity.json";

// IAM policy file which provides policies for each users.
pub const IAM_POLICY_FILE: &str = "policy.json";

// IAM group members file
pub const IAM_GROUP_MEMBERS_FILE: &str = "members.json";

// IAMUserType represents a user type inside s3.lite server
pub type IAMUserType = i64;

pub const UNKNOWN_IAM_USER_TYPE: IAMUserType = -1;
pub const REG_USER: IAMUserType = 0;
pub const STS_USER: IAMUserType = 1;
pub const SVC_USER: IAMUserType = 2;

// UsersSysType - defines the type of users and groups system that is
// active on the server.
pub type UsersSysType = String;

// Types of users configured in the server.
// This mode uses the internal users system in s3.lite.
pub const SRV_USERS_SYS_TYPE: &str = "MinIOUsersSys";

// This mode uses users and groups from a configured LDAP
// server.
pub const LDAP_USERS_SYS_TYPE: &str = "LDAPUsersSys";

pub const STATUS_ENABLED: &str = "enabled";
pub const STATUS_DISABLED: &str = "disabled";

// iamStorageWatcher is implemented by `IAMStorageAPI` implementers that
// additionally support watching storage for changes.
pub trait IamStorageWatcher {
    fn watch(&self, ctx: &Ctx, key_path: &str) -> tokio::sync::mpsc::Receiver<IamWatchEvent>;
}

// Deletions occupy the original IAM config path. They contain no secret or
// grant and are hidden by the normal loaders, but remain available to heal
// and to timestamp comparisons after a restart. Do not age them out: a peer
// can be offline indefinitely.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)] // records of other kinds carry only some of these fields
#[serde(rename = "iamRevision")]
pub struct IamRevision {
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
    #[serde(rename = "UpdateDate")]
    pub update_date: Timestamp,
    #[serde(rename = "deleted")]
    pub deleted: bool,
    #[serde(rename = "revokedBefore")]
    pub revoked_before: Timestamp,
    #[serde(rename = "expiresAt", skip_serializing_if = "s3lite_time::Timestamp::is_zero")] // omitempty
    pub expires_at: Timestamp,
    #[serde(rename = "credentials")]
    pub credentials: auth::Credentials,
}

impl IamRevision {
    pub fn timestamp(&self) -> Timestamp {
        if self.update_date.is_after(self.updated_at) {
            return self.update_date.clone();
        }
        self.updated_at.clone()
    }
}

impl IamRevisionIndex {
    pub fn parent_revision(&self, user: &str) -> IamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let state = self.mu.read();
        let p = state.parents.get(user).cloned().unwrap_or_default();
        drop(state);
        IamRevision { deleted: p.deleted, revoked_before: p.before, ..Default::default() }
    }
}

pub fn iam_mapping_parent_path(path: &str) -> String {
    let t = path.strip_prefix(IAM_CONFIG_POLICY_DB_PREFIX).unwrap_or(path);
    // strings.Cut(t, "/")
    let Some((kind, name)) = t.split_once('/') else {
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

impl IamRevisionIndex {
    pub fn mapping_allowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        let index = self;
        if mp.deleted || index.get(path).deleted {
            return false;
        }
        let r = index.get(&iam_mapping_parent_path(path));
        !r.deleted && (r.revoked_before.is_zero() || mp.updated_at.is_after(r.revoked_before))
    }
}

// It is an optimization of the durable records, never a reason to delete them.
// This index is rebuilt by the existing IAM loaders and updated by successful
// storage operations. It avoids a second full IAM walk during every heal pass.
// It is an optimization of the durable records, never a reason to delete them.
// The index contains no secrets or grants.
#[derive(Debug, Clone, Default)]
pub struct IamParentRevision {
    pub deleted: bool,
    pub before: Timestamp,
}

// NOTE(port): fields guarded by `mu` live in iamRevisionIndexState.
#[derive(Default)]
pub struct IamRevisionIndexState {
    pub items: HashMap<String, IamRevision>,
    pub parents: HashMap<String, IamParentRevision>,
    pub floors: HashMap<String, Timestamp>,
    pub generation: u64,
}

#[derive(Default)]
pub struct IamRevisionIndex {
    pub mu: PLRwLock<IamRevisionIndexState>,
}

impl IamRevisionIndex {
    pub fn observe(&self, path: &str, data: &[u8]) {
        let index = self;
        if !path.starts_with(&format!("{}/", IAM_CONFIG_PREFIX)) {
            return;
        }
        let mut r: IamRevision = match serde_json::from_slice(data) {
            Ok(r) => r,
            Err(_) => return, // The caller reports malformed data using its normal decoder.
        };
        r.credentials = auth::Credentials { parent_user: r.credentials.parent_user.clone(), expiration: r.credentials.expiration.clone(), ..Default::default() };
        let mut state = index.mu.write();
        // NOTE(port): Go defers the `parents` update (runs at function exit, before Unlock) when path is under
        // iamConfigUsersPrefix; here the body runs in observeLocked and the deferred part runs right after it.
        Self::observe_locked(&mut state, path, r);
        if path.starts_with(IAM_CONFIG_USERS_PREFIX) {
            // Keep a compact name-keyed view for the authentication hot path;
            // constructing a config path on every S3 request allocates needlessly.
            let t = path.strip_prefix(IAM_CONFIG_USERS_PREFIX).unwrap_or(path);
            let name = t.strip_suffix(&format!("/{}", IAM_IDENTITY_FILE)).unwrap_or(t).to_string();
            if let Some(current) = state.items.get(path).cloned() {
                state.parents.insert(name, IamParentRevision { deleted: current.deleted, before: current.revoked_before.clone() });
            } else {
                state.parents.remove(&name);
            }
        }
    }

    fn observe_locked(state: &mut IamRevisionIndexState, path: &str, mut r: IamRevision) {
        if let Some(floor) = state.floors.get(path)
            && r.timestamp().is_before(floor) {
                return;
            }
        if let Some(previous) = state.items.get(path)
            && !Self::merge_with_previous(previous, &mut r) {
                return;
            }
        if r.deleted && !r.expires_at.is_zero() && utc_now().is_after(r.expires_at) {
            if state.items.remove(path).is_some() {
                state.generation += 1;
            }
            state.floors.remove(path);
            return;
        }
        if !r.deleted && r.revoked_before.is_zero() {
            Self::untrack(state, path, &r);
            return;
        }
        state.items.insert(path.to_string(), r);
        state.floors.remove(path);
        state.generation += 1;
    }

    // mergeWithPrevious folds the tracked `previous` revision into the observation `r`; false when `r` is stale or
    // changes nothing.
    fn merge_with_previous(previous: &IamRevision, r: &mut IamRevision) -> bool {
        // A concurrent read that began before a write must not roll it back.
        if previous.timestamp().is_after(r.timestamp()) || (previous.deleted && !r.deleted && !r.timestamp().is_after(previous.timestamp())) {
            return false;
        }
        if previous.revoked_before.is_after(r.revoked_before) {
            r.revoked_before = previous.revoked_before.clone();
        }
        !(previous.timestamp().is_equal(r.timestamp()) && previous.deleted == r.deleted && previous.revoked_before.is_equal(r.revoked_before))
    }

    // untrack drops the entry of a live, never revoked item; a floor remembers how fresh the observation was.
    fn untrack(state: &mut IamRevisionIndexState, path: &str, r: &IamRevision) {
        let tracked = state.items.contains_key(path);
        let has_floor = state.floors.contains_key(path);
        if tracked || has_floor {
            state.floors.insert(path.to_string(), r.timestamp());
        }
        if tracked {
            state.items.remove(path);
            state.generation += 1;
        }
    }

    pub fn get(&self, path: &str) -> IamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let state = self.mu.read();
        state.items.get(path).cloned().unwrap_or_default()
    }

    pub fn snapshot(&self) -> HashMap<String, IamRevision> {
        let mut state = self.mu.write();
        let paths: Vec<String> = state.items.keys().cloned().collect();
        for path in paths {
            let r = state.items.get(&path).unwrap();
            if r.deleted && !r.expires_at.is_zero() && utc_now().is_after(r.expires_at) {
                state.items.remove(&path);
                state.floors.remove(&path);
                state.generation += 1;
            }
        }
        state.items.clone()
    }

    pub fn count(&self) -> usize {
        let state = self.mu.read();
        state.items.len()
    }

    // A process-local generation plus the protocol's instance ID is sufficient
    // for acknowledgements. Avoid hashing the entire index on every IAM write.
    pub fn digest(&self) -> String {
        let state = self.mu.read();
        format!("{:x}:{:x}", state.generation, state.items.len())
    }

    pub fn forget(&self, path: &str) {
        let mut state = self.mu.write();
        if state.items.contains_key(path) {
            state.items.remove(path);
            state.generation += 1;
        }
        state.floors.remove(path);
        if path.starts_with(IAM_CONFIG_USERS_PREFIX) {
            let t = path.strip_prefix(IAM_CONFIG_USERS_PREFIX).unwrap_or(path);
            let name = t.strip_suffix(&format!("/{}", IAM_IDENTITY_FILE)).unwrap_or(t);
            state.parents.remove(name);
        }
    }
}

// JWT / LDAP claim keys of the credentials the IAM system issues (the STS handlers and the admin handlers
// build claims with these names; moved down from cmd::sts_handlers).
pub const EXP_CLAIM: &str = "exp";
pub const LDAP_USER: &str = "ldapUser"; // this is a key name for a normalized DN value
pub const LDAP_ACTUAL_USER: &str = "ldapActualUser"; // this is a key name for the actual DN value
pub const LDAP_USER_N: &str = "ldapUsername"; // this is a key name for the short/login username
// Claim key-prefix for LDAP attributes
pub const LDAP_ATTRIB_PREFIX: &str = "ldapAttrib_";
