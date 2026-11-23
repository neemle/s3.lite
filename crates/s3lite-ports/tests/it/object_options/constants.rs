use crate::common::{FakeRWLocker, ctx};
use s3lite_time::Timestamp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ports::cmd::engine_vocab::{
    DeleteAllMatch, DeleteAllResult, MARK_DELETE, NO_OP, ObjectLockState, PURGE, SRBucketDeleteOp,
    delete_all_version_id,
};
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, ExpirationOptions, MakeBucketOptions, ObjectOptions,
    TransitionOptions, WALK_VERSIONS_SORT_ASC, WALK_VERSIONS_SORT_DESC, WalkOptions,
    eval_metadata_fn_sync,
};
use s3lite_types::reloc::replication::{ReplicateDecision, new_replicate_target_decision};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use std::sync::Arc;

pub(super) const ARN: &str = "arn:minio:replication::id:dest";

pub(super) const VID: &str = "7f1c9a0e-0000-4000-8000-000000000001";
