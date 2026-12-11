use super::*;
use crate::{
    DecomBucketInfo, ObjectLayerDeps, PoolDecommissionInfo, StorageError,
    pool_admin_test_support::{
        EXPIRE_ALL_ARCHIVE_VERSIONS, EXPIRE_ARCHIVE, MOVING_BUCKET, MOVING_OBJECT, TIERED_ID, TIERED_OBJECT,
        assert_expired_from_pools, assert_marker_moved, assert_object_moved, configured_memory_pools, drive::TestDrive,
        enable_versioning, in_memory_pools, listing_of_removed_tiered_version, listing_of_removed_version,
        offline_pools, pools_with_drives, record_notifications, remove_versions_after_listing, set_lifecycle,
        write_damaged_archive_metadata, write_expired_restore, write_marker, write_moving_object,
        write_moving_object_at, write_moving_revision, write_tiered_object, write_tiered_revision,
    },
};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;
use std::sync::Arc;

mod decommission_refusals;
mod decommission_cancel_and_pending;
mod decommission_persisted_state;
mod decommission_moves;
mod decommission_unreadable_sources;
mod decommission_cancel_events;
use decommission_refusals::*;
