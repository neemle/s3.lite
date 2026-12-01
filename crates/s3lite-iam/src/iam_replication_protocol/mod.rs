//! PORT OF go-src/cmd/iam-replication-protocol.go (365 lines)

#![warn(unused_must_use)]

mod constants;
mod iam_revision_status;
mod iam_revision_batch_error;
mod iam_revision_progress;
mod iam_store_sys_iam_replication_protocol1;
mod iam_apply;
mod iam_group_snapshot;
mod replication_item_builder;

#[cfg(test)]
mod revision_unit_tests;
#[cfg(test)]
mod revision_status_tests;

pub use constants::IAM_REVISION_INSTANCE;
pub use iam_revision_status::IamRevisionStatus;
pub use iam_revision_batch_error::IamRevisionBatchError;
pub use iam_revision_progress::IamRevisionProgress;
pub use iam_store_sys_iam_replication_protocol1::IAMStoreSysIamReplicationProtocol1;
pub use iam_apply::{acknowledged_revision_reply, apply_iam_replication_item, execute_iam_revision_request};
pub use iam_group_snapshot::IamGroupSnapshot;
pub use replication_item_builder::ReplicationItemBuilder;
pub use s3lite_ports::cmd::iam_cache::IamRecordBoundary;
