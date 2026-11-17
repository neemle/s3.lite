//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use const_format::concatcp;
use parking_lot::RwLock as PLRwLock;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

// `cmd::config::sysConfigPrefix` (not part of this crate yet): the config prefix inside the meta bucket.
const sysConfigPrefix: &str = "config";

// cmd::UTCNow: the current time in UTC.
fn UTCNow() -> Timestamp {
    Timestamp::now()
}

#[derive(Default, Clone)]
pub struct iamWatchEvent {
    pub isCreated: bool, // !isCreated implies a delete event.
    pub keyPath: String,
}

pub fn getGroupInfoPath(group: &str) -> String {
    pathJoin(&[iamConfigGroupsPrefix, group, iamGroupMembersFile])
}

pub fn getPolicyDocPath(name: &str) -> String {
    pathJoin(&[iamConfigPoliciesPrefix, name, iamPolicyFile])
}

pub fn getMappedPolicyPath(name: &str, userType: IAMUserType, isGroup: bool) -> String {
    if isGroup {
        return pathJoin(&[iamConfigPolicyDBGroupsPrefix, &(name.to_string() + ".json")]);
    }
    match userType {
        svcUser => pathJoin(&[iamConfigPolicyDBServiceAccountsPrefix, &(name.to_string() + ".json")]),
        stsUser => pathJoin(&[iamConfigPolicyDBSTSUsersPrefix, &(name.to_string() + ".json")]),
        _ => pathJoin(&[iamConfigPolicyDBUsersPrefix, &(name.to_string() + ".json")]),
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

    pub fn serialize<S: Serializer>(m: &HashMap<String, Timestamp>, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut sorted: Vec<(&String, &Timestamp)> = m.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0)); // encoding/json sorts map keys
        let mut out = s.serialize_map(Some(sorted.len()))?;
        for (k, v) in sorted {
            out.serialize_entry(k, &W(*v))?;
        }
        out.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<HashMap<String, Timestamp>, D::Error> {
        let m: Option<HashMap<String, W>> = Option::deserialize(d)?;
        Ok(m.unwrap_or_default().into_iter().map(|(k, v)| (k, v.0)).collect())
    }
}

fn go_null_vec<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    use serde::Deserialize;
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

// UserIdentity represents a user's secret key and their status
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct UserIdentity {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub Deleted: bool,
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub RevokedBefore: Timestamp,
    #[serde(rename = "expiresAt", default, with = "s3lite_time::go_json")]
    pub ExpiresAt: Timestamp,
    #[serde(rename = "version", default)]
    pub Version: i64,
    #[serde(rename = "credentials", default)]
    pub Credentials: auth::Credentials,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub UpdatedAt: Timestamp,
}

pub fn newUserIdentity(cred: auth::Credentials) -> UserIdentity {
    UserIdentity { Version: 1, Credentials: cred, UpdatedAt: UTCNow(), ..Default::default() }
}

// GroupInfo contains info about a group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct GroupInfo {
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub RevokedBefore: Timestamp,
    #[serde(rename = "memberGrants", default, skip_serializing_if = "HashMap::is_empty", with = "go_time_map")]
    pub MemberGrants: HashMap<String, Timestamp>,
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub Deleted: bool,
    #[serde(rename = "version", default)]
    pub Version: i64,
    #[serde(rename = "status", default)]
    pub Status: String,
    #[serde(rename = "members", default, deserialize_with = "go_null_vec")]
    pub Members: Vec<String>,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub UpdatedAt: Timestamp,
}

pub fn newGroupInfo(members: Vec<String>) -> GroupInfo {
    GroupInfo { Version: 1, Status: statusEnabled.to_string(), Members: members, UpdatedAt: UTCNow(), ..Default::default() }
}

// MappedPolicy represents a policy name mapped to a user or group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct MappedPolicy {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub Deleted: bool,
    #[serde(rename = "version", default)]
    pub Version: i64,
    #[serde(rename = "policy", default)]
    pub Policies: String,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub UpdatedAt: Timestamp,
}

// The concurrent map of the policy names mapped to users, STS accounts or groups.
pub type MappedPolicyMap = dashmap::DashMap<String, MappedPolicy>;

// snapshot copies the entries of a concurrent map, so a loop over them may change the map (a live `iter()` holds
// shard locks, and a change of the same map from inside it deadlocks).
pub fn snapshot<K: Clone + Eq + std::hash::Hash, V: Clone>(m: &dashmap::DashMap<K, V>) -> Vec<(K, V)> {
    m.iter().map(|e| (e.key().clone(), e.value().clone())).collect()
}

// mappedPoliciesToMap copies the map of mapped policies to a regular map.
pub fn mappedPoliciesToMap(m: &MappedPolicyMap) -> HashMap<String, MappedPolicy> {
    snapshot(m).into_iter().collect()
}

impl MappedPolicy {
    // converts a mapped policy into a slice of distinct policies
    pub fn toSlice(&self) -> Vec<String> {
        let mut policies: Vec<String> = Vec::new();
        for policy in self.Policies.split(',') {
            if policy.trim() == "" {
                continue;
            }
            policies.push(policy.to_string());
        }
        policies
    }

    pub fn policySet(&self) -> set::StringSet {
        set::CreateStringSet(self.toSlice())
    }
}

pub fn newMappedPolicy(policy: &str) -> MappedPolicy {
    MappedPolicy { Version: 1, Policies: policy.to_string(), UpdatedAt: UTCNow(), ..Default::default() }
}

// PolicyDoc represents an IAM policy with some metadata.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct PolicyDoc {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub Deleted: bool,
    #[serde(rename = "Version", default, skip_serializing_if = "iam_store_is_zero")] // json:",omitempty"
    pub Version: i64,
    #[serde(rename = "Policy", default)]
    pub Policy: policy::Policy,
    #[serde(rename = "CreateDate", default, with = "s3lite_time::go_json")]
    pub CreateDate: Timestamp,
    #[serde(rename = "UpdateDate", default, with = "s3lite_time::go_json")]
    pub UpdateDate: Timestamp,
}

pub(super) fn iam_store_is_zero(v: &i64) -> bool {
    *v == 0
}

pub fn newPolicyDoc(p: policy::Policy) -> PolicyDoc {
    let now = UTCNow().round(std::time::Duration::from_millis(1));
    PolicyDoc {
        Version: 1,
        Policy: p,
        CreateDate: now.clone(),
        UpdateDate: now,
        ..Default::default()
    }
}

// defaultPolicyDoc - used to wrap a default policy as PolicyDoc.
pub fn defaultPolicyDoc(p: policy::Policy) -> PolicyDoc {
    PolicyDoc {
        Version: 1,
        Policy: p,
        ..Default::default()
    }
}

impl PolicyDoc {
    pub fn update(&mut self, p: policy::Policy) {
        let now = UTCNow().round(std::time::Duration::from_millis(1));
        self.UpdateDate = now.clone();
        if self.CreateDate.is_zero() {
            self.CreateDate = now;
        }
        self.Policy = p;
    }

    // parseJSON parses both the old and the new format for storing policy
    // definitions.
    //
    // The on-disk format of policy definitions has changed (around early 12/2021)
    // from policy.Policy to PolicyDoc. To avoid a migration, loading supports
    // both the old and the new formats.
    pub fn parseJSON(&mut self, data: &[u8]) -> Result<()> {
        // json := jsoniter.ConfigCompatibleWithStandardLibrary
        let mut doc = PolicyDoc::default();
        match serde_json::from_slice::<PolicyDoc>(data) {
            Err(err) => {
                match serde_json::from_slice::<policy::Policy>(data) {
                    Err(_err2) => {
                        // Just return the first error.
                        return Err(err.into());
                    }
                    Ok(p) => {
                        doc.Policy = p;
                    }
                }
                self.Policy = doc.Policy;
                Ok(())
            }
            Ok(d) => {
                *self = d;
                Ok(())
            }
        }
    }
}

pub fn getUserIdentityPath(user: &str, userType: IAMUserType) -> String {
    
    let basePath: &str = match userType {
        svcUser => {
            iamConfigServiceAccountsPrefix
        }
        stsUser => {
            iamConfigSTSPrefix
        }
        _ => {
            iamConfigUsersPrefix
        }
    };
    pathJoin(&[basePath, user, iamIdentityFile])
}

// IAM configuration directory.
pub const iamConfigPrefix: &str = concatcp!(sysConfigPrefix, "/iam");

// IAM users directory.
pub const iamConfigUsersPrefix: &str = concatcp!(iamConfigPrefix, "/users/");

// IAM service accounts directory.
pub const iamConfigServiceAccountsPrefix: &str = concatcp!(iamConfigPrefix, "/service-accounts/");

// IAM groups directory.
pub const iamConfigGroupsPrefix: &str = concatcp!(iamConfigPrefix, "/groups/");

// IAM policies directory.
pub const iamConfigPoliciesPrefix: &str = concatcp!(iamConfigPrefix, "/policies/");

// IAM sts directory.
pub const iamConfigSTSPrefix: &str = concatcp!(iamConfigPrefix, "/sts/");

// IAM Policy DB prefixes.
pub const iamConfigPolicyDBPrefix: &str = concatcp!(iamConfigPrefix, "/policydb/");
pub const iamConfigPolicyDBUsersPrefix: &str = concatcp!(iamConfigPolicyDBPrefix, "users/");
pub const iamConfigPolicyDBSTSUsersPrefix: &str = concatcp!(iamConfigPolicyDBPrefix, "sts-users/");
pub const iamConfigPolicyDBServiceAccountsPrefix: &str = concatcp!(iamConfigPolicyDBPrefix, "service-accounts/");
pub const iamConfigPolicyDBGroupsPrefix: &str = concatcp!(iamConfigPolicyDBPrefix, "groups/");

// IAM identity file which captures identity credentials.
pub const iamIdentityFile: &str = "identity.json";

// IAM policy file which provides policies for each users.
pub const iamPolicyFile: &str = "policy.json";

// IAM group members file
pub const iamGroupMembersFile: &str = "members.json";

// IAMUserType represents a user type inside s3.lite server
pub type IAMUserType = i64;

pub const unknownIAMUserType: IAMUserType = -1;
pub const regUser: IAMUserType = 0;
pub const stsUser: IAMUserType = 1;
pub const svcUser: IAMUserType = 2;

// UsersSysType - defines the type of users and groups system that is
// active on the server.
pub type UsersSysType = String;

// Types of users configured in the server.
// This mode uses the internal users system in s3.lite.
pub const SrvUsersSysType: &str = "MinIOUsersSys";

// This mode uses users and groups from a configured LDAP
// server.
pub const LDAPUsersSysType: &str = "LDAPUsersSys";

pub const statusEnabled: &str = "enabled";
pub const statusDisabled: &str = "disabled";

// iamStorageWatcher is implemented by `IAMStorageAPI` implementers that
// additionally support watching storage for changes.
pub trait iamStorageWatcher {
    fn watch(&self, ctx: &Ctx, keyPath: &str) -> tokio::sync::mpsc::Receiver<iamWatchEvent>;
}

// Deletions occupy the original IAM config path. They contain no secret or
// grant and are hidden by the normal loaders, but remain available to heal
// and to timestamp comparisons after a restart. Do not age them out: a peer
// can be offline indefinitely.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)] // records of other kinds carry only some of these fields
pub struct iamRevision {
    #[serde(rename = "updatedAt")]
    pub UpdatedAt: Timestamp,
    #[serde(rename = "UpdateDate")]
    pub UpdateDate: Timestamp,
    #[serde(rename = "deleted")]
    pub Deleted: bool,
    #[serde(rename = "revokedBefore")]
    pub RevokedBefore: Timestamp,
    #[serde(rename = "expiresAt", skip_serializing_if = "s3lite_time::Timestamp::is_zero")] // omitempty
    pub ExpiresAt: Timestamp,
    #[serde(rename = "credentials")]
    pub Credentials: auth::Credentials,
}

impl iamRevision {
    pub fn timestamp(&self) -> Timestamp {
        if self.UpdateDate.is_after(self.UpdatedAt) {
            return self.UpdateDate.clone();
        }
        self.UpdatedAt.clone()
    }
}

impl iamRevisionIndex {
    pub fn parentRevision(&self, user: &str) -> iamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let st = self.mu.read();
        let p = st.parents.get(user).cloned().unwrap_or_default();
        drop(st);
        iamRevision { Deleted: p.deleted, RevokedBefore: p.before, ..Default::default() }
    }
}

pub fn iamMappingParentPath(path: &str) -> String {
    let t = path.strip_prefix(iamConfigPolicyDBPrefix).unwrap_or(path);
    // strings.Cut(t, "/")
    let Some((kind, name)) = t.split_once('/') else {
        return String::new();
    };
    let name = name.strip_suffix(".json").unwrap_or(name);
    match kind {
        "users" | "sts-users" => return getUserIdentityPath(name, regUser),
        "service-accounts" => return getUserIdentityPath(name, svcUser),
        "groups" => return getGroupInfoPath(name),
        _ => {}
    }
    String::new()
}

impl iamRevisionIndex {
    pub fn mappingAllowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        let idx = self;
        if mp.Deleted || idx.get(path).Deleted {
            return false;
        }
        let r = idx.get(&iamMappingParentPath(path));
        !r.Deleted && (r.RevokedBefore.is_zero() || mp.UpdatedAt.is_after(r.RevokedBefore))
    }
}

// It is an optimization of the durable records, never a reason to delete them.
// This index is rebuilt by the existing IAM loaders and updated by successful
// storage operations. It avoids a second full IAM walk during every heal pass.
// It is an optimization of the durable records, never a reason to delete them.
// The index contains no secrets or grants.
#[derive(Debug, Clone, Default)]
pub struct iamParentRevision {
    pub deleted: bool,
    pub before: Timestamp,
}

// NOTE(port): fields guarded by `mu` live in iamRevisionIndexState.
#[derive(Default)]
pub struct iamRevisionIndexState {
    pub items: HashMap<String, iamRevision>,
    pub parents: HashMap<String, iamParentRevision>,
    pub floors: HashMap<String, Timestamp>,
    pub generation: u64,
}

#[derive(Default)]
pub struct iamRevisionIndex {
    pub mu: PLRwLock<iamRevisionIndexState>,
}

impl iamRevisionIndex {
    pub fn observe(&self, path: &str, data: &[u8]) {
        let idx = self;
        if !path.starts_with(&format!("{}/", iamConfigPrefix)) {
            return;
        }
        let mut r: iamRevision = match serde_json::from_slice(data) {
            Ok(r) => r,
            Err(_) => return, // The caller reports malformed data using its normal decoder.
        };
        r.Credentials = auth::Credentials { ParentUser: r.Credentials.ParentUser.clone(), Expiration: r.Credentials.Expiration.clone(), ..Default::default() };
        let mut st = idx.mu.write();
        // NOTE(port): Go defers the `parents` update (runs at function exit, before Unlock) when path is under
        // iamConfigUsersPrefix; here the body runs in observeLocked and the deferred part runs right after it.
        Self::observeLocked(&mut st, path, r);
        if path.starts_with(iamConfigUsersPrefix) {
            // Keep a compact name-keyed view for the authentication hot path;
            // constructing a config path on every S3 request allocates needlessly.
            let t = path.strip_prefix(iamConfigUsersPrefix).unwrap_or(path);
            let name = t.strip_suffix(&format!("/{}", iamIdentityFile)).unwrap_or(t).to_string();
            if let Some(current) = st.items.get(path).cloned() {
                st.parents.insert(name, iamParentRevision { deleted: current.Deleted, before: current.RevokedBefore.clone() });
            } else {
                st.parents.remove(&name);
            }
        }
    }

    fn observeLocked(st: &mut iamRevisionIndexState, path: &str, mut r: iamRevision) {
        if let Some(floor) = st.floors.get(path)
            && r.timestamp().is_before(floor) {
                return;
            }
        if let Some(previous) = st.items.get(path)
            && !Self::mergeWithPrevious(previous, &mut r) {
                return;
            }
        if r.Deleted && !r.ExpiresAt.is_zero() && UTCNow().is_after(r.ExpiresAt) {
            if st.items.remove(path).is_some() {
                st.generation += 1;
            }
            st.floors.remove(path);
            return;
        }
        if !r.Deleted && r.RevokedBefore.is_zero() {
            Self::untrack(st, path, &r);
            return;
        }
        st.items.insert(path.to_string(), r);
        st.floors.remove(path);
        st.generation += 1;
    }

    // mergeWithPrevious folds the tracked `previous` revision into the observation `r`; false when `r` is stale or
    // changes nothing.
    fn mergeWithPrevious(previous: &iamRevision, r: &mut iamRevision) -> bool {
        // A concurrent read that began before a write must not roll it back.
        if previous.timestamp().is_after(r.timestamp()) || (previous.Deleted && !r.Deleted && !r.timestamp().is_after(previous.timestamp())) {
            return false;
        }
        if previous.RevokedBefore.is_after(r.RevokedBefore) {
            r.RevokedBefore = previous.RevokedBefore.clone();
        }
        !(previous.timestamp().is_equal(r.timestamp()) && previous.Deleted == r.Deleted && previous.RevokedBefore.is_equal(r.RevokedBefore))
    }

    // untrack drops the entry of a live, never revoked item; a floor remembers how fresh the observation was.
    fn untrack(st: &mut iamRevisionIndexState, path: &str, r: &iamRevision) {
        let tracked = st.items.contains_key(path);
        let hasFloor = st.floors.contains_key(path);
        if tracked || hasFloor {
            st.floors.insert(path.to_string(), r.timestamp());
        }
        if tracked {
            st.items.remove(path);
            st.generation += 1;
        }
    }

    pub fn get(&self, path: &str) -> iamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let st = self.mu.read();
        st.items.get(path).cloned().unwrap_or_default()
    }

    pub fn snapshot(&self) -> HashMap<String, iamRevision> {
        let mut st = self.mu.write();
        let paths: Vec<String> = st.items.keys().cloned().collect();
        for path in paths {
            let r = st.items.get(&path).unwrap();
            if r.Deleted && !r.ExpiresAt.is_zero() && UTCNow().is_after(r.ExpiresAt) {
                st.items.remove(&path);
                st.floors.remove(&path);
                st.generation += 1;
            }
        }
        st.items.clone()
    }

    pub fn count(&self) -> usize {
        let st = self.mu.read();
        st.items.len()
    }

    // A process-local generation plus the protocol's instance ID is sufficient
    // for acknowledgements. Avoid hashing the entire index on every IAM write.
    pub fn digest(&self) -> String {
        let st = self.mu.read();
        format!("{:x}:{:x}", st.generation, st.items.len())
    }

    pub fn forget(&self, path: &str) {
        let mut st = self.mu.write();
        if st.items.contains_key(path) {
            st.items.remove(path);
            st.generation += 1;
        }
        st.floors.remove(path);
        if path.starts_with(iamConfigUsersPrefix) {
            let t = path.strip_prefix(iamConfigUsersPrefix).unwrap_or(path);
            let name = t.strip_suffix(&format!("/{}", iamIdentityFile)).unwrap_or(t);
            st.parents.remove(name);
        }
    }
}

// JWT / LDAP claim keys of the credentials the IAM system issues (the STS handlers, the admin handlers and the FTP / SFTP
// gateways all build claims with these names; moved down from cmd::sts_handlers for s3lite-gateway-ftp).
pub const expClaim: &str = "exp";
pub const ldapUser: &str = "ldapUser"; // this is a key name for a normalized DN value
pub const ldapActualUser: &str = "ldapActualUser"; // this is a key name for the actual DN value
pub const ldapUserN: &str = "ldapUsername"; // this is a key name for the short/login username
// Claim key-prefix for LDAP attributes
pub const ldapAttribPrefix: &str = "ldapAttrib_";
