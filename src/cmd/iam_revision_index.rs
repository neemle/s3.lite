//! PORT OF go-src/cmd/iam-revision-index.go (220 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::auth;
use crate::vendor::time;

// This index is rebuilt by the existing IAM loaders and updated by successful
// storage operations. It avoids a second full IAM walk during every heal pass.
// It is an optimization of the durable records, never a reason to delete them.
// The index contains no secrets or grants.
#[derive(Debug, Clone, Default)]
pub struct iamParentRevision {
    pub deleted: bool,
    pub before: time::Time,
}

// NOTE(port): fields guarded by `mu` live in iamRevisionIndexState.
#[derive(Default)]
pub struct iamRevisionIndexState {
    pub items: HashMap<String, iamRevision>,
    pub parents: HashMap<String, iamParentRevision>,
    pub floors: HashMap<String, time::Time>,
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
        if let Some(floor) = st.floors.get(path) {
            if r.timestamp().Before(floor) {
                return;
            }
        }
        if let Some(previous) = st.items.get(path) {
            // A concurrent read that began before a write must not roll it back.
            if previous.timestamp().After(&r.timestamp()) || (previous.Deleted && !r.Deleted && !r.timestamp().After(&previous.timestamp())) {
                return;
            }
            if previous.RevokedBefore.After(&r.RevokedBefore) {
                r.RevokedBefore = previous.RevokedBefore.clone();
            }
            if previous.timestamp().Equal(&r.timestamp()) && previous.Deleted == r.Deleted && previous.RevokedBefore.Equal(&r.RevokedBefore) {
                return;
            }
        }
        if r.Deleted && !r.ExpiresAt.IsZero() && UTCNow().After(&r.ExpiresAt) {
            if st.items.contains_key(path) {
                st.items.remove(path);
                st.generation += 1;
            }
            st.floors.remove(path);
            return;
        }
        if !r.Deleted && r.RevokedBefore.IsZero() {
            let tracked = st.items.contains_key(path);
            let hasFloor = st.floors.contains_key(path);
            if tracked || hasFloor {
                st.floors.insert(path.to_string(), r.timestamp());
            }
            if tracked {
                st.items.remove(path);
                st.generation += 1;
            }
            return;
        }
        st.items.insert(path.to_string(), r);
        st.floors.remove(path);
        st.generation += 1;
    }

    pub fn get(&self, path: &str) -> iamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let st = self.mu.read();
        return st.items.get(path).cloned().unwrap_or_default();
    }

    pub fn snapshot(&self) -> HashMap<String, iamRevision> {
        let mut st = self.mu.write();
        let paths: Vec<String> = st.items.keys().cloned().collect();
        for path in paths {
            let r = st.items.get(&path).unwrap();
            if r.Deleted && !r.ExpiresAt.IsZero() && UTCNow().After(&r.ExpiresAt) {
                st.items.remove(&path);
                st.floors.remove(&path);
                st.generation += 1;
            }
        }
        return st.items.clone();
    }

    pub fn count(&self) -> usize {
        let st = self.mu.read();
        return st.items.len();
    }

    // A process-local generation plus the protocol's instance ID is sufficient
    // for acknowledgements. Avoid hashing the entire index on every IAM write.
    pub fn digest(&self) -> String {
        let st = self.mu.read();
        return format!("{:x}:{:x}", st.generation, st.items.len());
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

impl iamCache {
    pub fn userRevocation(&self, user: &str) -> iamRevision {
        let c = self;
        let mut r = match &c.revisions {
            Some(rev) => rev.parentRevision(user),
            None => iamRevision::default(), // nil *iamRevisionIndex
        };
        if let Some(u) = c.iamUsersMap.get(user) {
            if u.RevokedBefore.After(&r.RevokedBefore) {
                r.RevokedBefore = u.RevokedBefore.clone();
            }
        }
        return r;
    }

    pub fn groupMemberAllowed(&self, member: &str, grantedAt: &time::Time, groupBoundary: &time::Time) -> bool {
        let c = self;
        let r = c.userRevocation(member);
        return !r.Deleted && (r.RevokedBefore.IsZero() || grantedAt.After(&r.RevokedBefore)) && (groupBoundary.IsZero() || grantedAt.After(groupBoundary));
    }
}

pub fn iamMappingParentPath(path: &str) -> String {
    let t = path.strip_prefix(iamConfigPolicyDBPrefix).unwrap_or(path);
    // strings.Cut(t, "/")
    let (kind, name) = match t.split_once('/') {
        Some((k, n)) => (k, n),
        None => return String::new(),
    };
    let name = name.strip_suffix(".json").unwrap_or(name);
    match kind {
        "users" | "sts-users" => return getUserIdentityPath(name, regUser),
        "service-accounts" => return getUserIdentityPath(name, svcUser),
        "groups" => return getGroupInfoPath(name),
        _ => {}
    }
    return String::new();
}

impl iamRevisionIndex {
    pub fn mappingAllowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        let idx = self;
        if mp.Deleted || idx.get(path).Deleted {
            return false;
        }
        let r = idx.get(&iamMappingParentPath(path));
        return !r.Deleted && (r.RevokedBefore.IsZero() || mp.UpdatedAt.After(&r.RevokedBefore));
    }
}

impl iamCache {
    // Apply the persisted commit boundary even before dependent cache cleanup has
    // completed. The map namespace is part of the authorization record's identity.
    pub fn cachedMappedPolicy(&self, name: &str, userType: IAMUserType, isGroup: bool) -> (MappedPolicy, bool) {
        let c = self;
        let (mp, ok): (MappedPolicy, bool);
        if isGroup {
            (mp, ok) = c.iamGroupPolicyMap.Load(&name.to_string());
        } else if userType == stsUser {
            (mp, ok) = c.iamSTSPolicyMap.Load(&name.to_string());
        } else {
            (mp, ok) = c.iamUserPolicyMap.Load(&name.to_string());
        }
        if !ok || !c.revisions.as_ref().unwrap().mappingAllowed(&getMappedPolicyPath(name, userType, isGroup), &mp) {
            return (MappedPolicy::default(), false);
        }
        return (mp, true);
    }
}

impl iamRevisionIndex {
    pub fn parentRevision(&self, user: &str) -> iamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let st = self.mu.read();
        let p = st.parents.get(user).cloned().unwrap_or_default();
        drop(st);
        return iamRevision { Deleted: p.deleted, RevokedBefore: p.before, ..Default::default() };
    }
}
