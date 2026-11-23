//! In-memory IAM cache (`iamCache`) with the operations over it that need no storage: the group membership maps, the
//! policy-mapping resolution (`policyDBGet`, `policyDBGetGroups`, `iamMappingLoader`) and the revision bookkeeping. It
//! lives next to `IAMStorageAPI` (whose `cacheLock` hands it out) and moved with its four inherent impl blocks as one
//! unit; the stores (object, etcd) and `the IAM store` stay in the root crate.

#![warn(unused_must_use)]

mod iam_cache;
mod iam_cache_group_policy;
mod iam_cache_effective_add;
mod iam_cache_2;
mod iam_mapping_loader;
mod iam_group_grants;
mod member_grant_mode;
mod iam_record_boundary;
mod iam_replication_at;

pub use iam_cache::IamCache;
pub use iam_cache_2::{iam_replication_time, new_iam_cache};
pub use iam_mapping_loader::IamMappingLoader;
pub use iam_group_grants::IamGroupGrants;
pub use iam_record_boundary::IamRecordBoundary;
pub use iam_replication_at::IamReplicationAt;

use iam_cache_2::{join_group_policies};
use member_grant_mode::{MemberGrantMode};
