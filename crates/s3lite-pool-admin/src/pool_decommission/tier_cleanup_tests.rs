use super::{ErasureServerPoolsPoolDecommission4, ErasureServerPoolsPoolDecommission5};
use crate::{
    ERR_TIER_NOT_FOUND, ErasureServerPools, ErasureServerPoolsPoolRebalance2, FileInfo, ObjectLayer, ObjectRef,
    TierConfigEditing, TierConfigReloading, TierLookup, XlMetaV2,
    admin_types::{TierConfig, TierCreds},
    pool_admin_test_support::{
        MOVING_BUCKET, MOVING_OBJECT, TIERED_ID, TIERED_OBJECT, configured_memory_pools, in_memory_pools,
        transition_after_listing, write_tiered_object,
    },
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::{
    cmd::{RemoteVersionID, WarmBackendGetOpts},
    ports::{
        storage::{DeleteVersionOpts, StoragePath},
        tier::WarmBackend,
    },
};
use s3lite_time::Timestamp;
use std::{collections::HashMap, sync::Arc};
use tokio::io::AsyncRead;

mod tier_cleanup_migration;
mod tier_cleanup_missing_payloads;
use tier_cleanup_migration::*;
