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
use crate::reloc::iam::constants::IAM_CONFIG_PREFIX;
use crate::reloc::iam::path_policy::{iam_mapping_parent_path, snapshot};
use crate::reloc::iam::mapped_policy::MappedPolicy;
use crate::reloc::iam::iam_revision::IamRevision;
use crate::reloc::iam::iam_revision_index_state::IamRevisionIndexState;

impl IamRevisionIndex {
pub fn parent_revision(&self, user: &str) -> IamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let state = self.mu.read();
        let parent = state.parents.get(user).cloned().unwrap_or_default();
        drop(state);
        IamRevision { deleted: parent.deleted, revoked_before: parent.before, ..Default::default() }
    }
}

impl IamRevisionIndex {
pub fn mapping_allowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        let index = self;
        if mp.deleted || index.get(path).deleted {
            return false;
        }
        let revision = index.get(&iam_mapping_parent_path(path));
        !revision.deleted && (revision.revoked_before.is_zero() || mp.updated_at.is_after(revision.revoked_before))
    }
}

#[derive(Default)]
pub struct IamRevisionIndex {
    mu: PLRwLock<IamRevisionIndexState>,
}

impl IamRevisionIndex {
pub fn observe(&self, path: &str, data: &[u8]) {
        if !path.starts_with(&format!("{}/", IAM_CONFIG_PREFIX)) {
            return;
        }
        let mut revision: IamRevision = match serde_json::from_slice(data) {
            Ok(revision) => revision,
            Err(_) => return, // The caller reports malformed data using its normal decoder.
        };
        revision.credentials = auth::Credentials { parent_user: revision.credentials.parent_user.clone(), expiration: revision.credentials.expiration.clone(), ..Default::default() };
        let mut state = self.mu.write();
        // NOTE(port): Go defers the `parents` update (runs at function exit, before Unlock) when path is under
        // iamConfigUsersPrefix; here the body runs in `observe` and the deferred part runs right after it.
        state.observe(path, revision);
        state.refresh_parent(path);
    }

pub fn get(&self, path: &str) -> IamRevision {
        // if idx == nil { return iamRevision{} } -- receiver is never nil in Rust
        let state = self.mu.read();
        state.items.get(path).cloned().unwrap_or_default()
    }

pub fn snapshot(&self) -> HashMap<String, IamRevision> {
        self.mu.write().snapshot()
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
        self.mu.write().forget(path);
    }
}
