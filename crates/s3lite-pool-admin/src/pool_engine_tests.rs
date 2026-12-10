use crate::{
    EndpointServerPools, ObjectLayerDeps, PoolAdministration, PoolDecommissionControl, PoolDecommissionInfo,
    PoolOpError, PoolRebalanceControl, PoolRebalanceRunner, REBAL_STARTED, RebalanceMeta, RebalanceStats, RequestError,
    new_erasure_server_pools,
    pool_admin_test_support::{drive::TestDrive, offline_pools, pool_endpoints},
};
use s3lite_ctx::Ctx;
use s3lite_erasure::{
    cmd::new_format_erasure_v3,
    env::{EngineHost, StorageOpts},
};
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::{
    cmd::{Endpoint, StorageError},
    domain::types::format_meta::FORMAT_CONFIG_FILE,
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

mod pool_construction;
mod pool_status_and_rebalance_stop;
