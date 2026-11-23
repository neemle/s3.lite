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
use crate::reloc::iam::constants::{IAM_CONFIG_USERS_PREFIX, IAM_IDENTITY_FILE};
use crate::reloc::iam::path_policy::snapshot;
use crate::reloc::iam::iam_revision::IamRevision;
use crate::reloc::iam::iam_parent_revision::IamParentRevision;

// NOTE(port): fields guarded by `mu` live in iamRevisionIndexState. The state owns its invariants: `generation` moves with
// every change of `items`, a dropped item never keeps its parent view.
#[derive(Default)]
pub struct IamRevisionIndexState {
    pub(super) items: HashMap<String, IamRevision>,
    pub(super) parents: HashMap<String, IamParentRevision>,
    pub(super) floors: HashMap<String, Timestamp>,
    pub(super) generation: u64,
}

impl IamRevisionIndexState {
// The name a user identity path is kept under in `parents`; `None` for a path of another kind.
    fn user_name(path: &str) -> Option<&str> {
        let trimmed = path.strip_prefix(IAM_CONFIG_USERS_PREFIX)?;
        Some(trimmed.strip_suffix(&format!("/{}", IAM_IDENTITY_FILE)).unwrap_or(trimmed))
    }

// Drops the tracked item of `path`; the generation moves only when there was one.
    fn drop_item(&mut self, path: &str) {
        if self.items.remove(path).is_some() {
            self.generation += 1;
        }
    }

pub(super) fn observe(&mut self, path: &str, mut revision: IamRevision) {
        if let Some(floor) = self.floors.get(path)
            && revision.timestamp().is_before(floor) {
                return;
            }
        if let Some(previous) = self.items.get(path)
            && !revision.merge_previous(previous) {
                return;
            }
        if revision.is_expired_tombstone() {
            self.drop_item(path);
            self.floors.remove(path);
            return;
        }
        if !revision.deleted && revision.revoked_before.is_zero() {
            self.untrack(path, &revision);
            return;
        }
        self.items.insert(path.to_string(), revision);
        self.floors.remove(path);
        self.generation += 1;
    }

// untrack drops the entry of a live, never revoked item; a floor remembers how fresh the observation was.
    fn untrack(&mut self, path: &str, revision: &IamRevision) {
        if self.items.contains_key(path) || self.floors.contains_key(path) {
            self.floors.insert(path.to_string(), revision.timestamp());
        }
        self.drop_item(path);
    }

// Keeps a compact name-keyed view for the authentication hot path; constructing a config path on every S3 request
    // allocates needlessly.
    pub(super) fn refresh_parent(&mut self, path: &str) {
        let Some(name) = Self::user_name(path) else { return };
        match self.items.get(path) {
            Some(current) => {
                let parent = IamParentRevision { deleted: current.deleted, before: current.revoked_before.clone() };
                self.parents.insert(name.to_string(), parent);
            }
            None => {
                self.parents.remove(name);
            }
        }
    }

pub(super) fn forget(&mut self, path: &str) {
        self.drop_item(path);
        self.floors.remove(path);
        if let Some(name) = Self::user_name(path) {
            self.parents.remove(name);
        }
    }

// The tracked revisions, after the expired tombstones are dropped.
    pub(super) fn snapshot(&mut self) -> HashMap<String, IamRevision> {
        let expired: Vec<String> = self.items.iter().filter(|(_, revision)| revision.is_expired_tombstone()).map(|(path, _)| path.clone()).collect();
        for path in expired {
            self.drop_item(&path);
            self.floors.remove(&path);
        }
        self.items.clone()
    }
}
