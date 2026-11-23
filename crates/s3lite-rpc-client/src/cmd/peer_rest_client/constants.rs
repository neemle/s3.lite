use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_types::cmd::{BucketInfo, BucketStats, BucketStatsMap, StorageInfo, VolInfo};
use s3lite_types::cmd::bucket_options::BucketOptions;
use std::sync::{Arc, LazyLock};
use crate::internal::{grid, logger, rest};
use crate::internal::bucket::bandwidth;
use crate::{admin_types, gob};
use crate::cmd::storage_rest_client::{is_network_error, wait_for_http_response};
use crate::env::{RpcClientHost, internode_transport};
use crate::logging::{bug_log_if, peers_log_if};
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_DURATION, PEER_REST_GROUP,
    PEER_REST_IS_GROUP, PEER_REST_LOG_MASK, PEER_REST_METHOD_COMMIT_BINARY,
    PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA,
    PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_GET_REPLICATION_MRF,
    PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF, PEER_REST_METHOD_START_PROFILING,
    PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_METRICS, PEER_REST_PATH, PEER_REST_POLICY,
    PEER_REST_PROFILER, PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_START_REBALANCE,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE,
};
use anyhow::anyhow;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::IAMUserType;
use crate::prelude::Result;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;

pub static AO_BUCKET_INFO: LazyLock<Arc<grid::ArrayOf<BucketInfo>>> = LazyLock::new(|| grid::new_array_of(BucketInfo::default));

pub static ADMIN_TYPES_BG_HEAL_STATE: LazyLock<Arc<grid::JSONPool<admin_types::BgHealState>>> = LazyLock::new(grid::new_json_pool::<admin_types::BgHealState>);

pub static ADMIN_TYPES_HEAL_RESULT_ITEM: LazyLock<Arc<grid::JSONPool<admin_types::HealResultItem>>> = LazyLock::new(grid::new_json_pool::<admin_types::HealResultItem>);

pub static ADMIN_TYPES_CP_US: LazyLock<Arc<grid::JSONPool<admin_types::CPUs>>> = LazyLock::new(grid::new_json_pool::<admin_types::CPUs>);

pub static ADMIN_TYPES_MEM_INFO: LazyLock<Arc<grid::JSONPool<admin_types::MemInfo>>> = LazyLock::new(grid::new_json_pool::<admin_types::MemInfo>);

pub static ADMIN_TYPES_NET_INFO: LazyLock<Arc<grid::JSONPool<admin_types::NetInfo>>> = LazyLock::new(grid::new_json_pool::<admin_types::NetInfo>);

pub static ADMIN_TYPES_OS_INFO: LazyLock<Arc<grid::JSONPool<admin_types::OSInfo>>> = LazyLock::new(grid::new_json_pool::<admin_types::OSInfo>);

pub static ADMIN_TYPES_PARTITIONS: LazyLock<Arc<grid::JSONPool<admin_types::Partitions>>> = LazyLock::new(grid::new_json_pool::<admin_types::Partitions>);

pub static ADMIN_TYPES_PROC_INFO: LazyLock<Arc<grid::JSONPool<admin_types::ProcInfo>>> = LazyLock::new(grid::new_json_pool::<admin_types::ProcInfo>);

pub static ADMIN_TYPES_SERVER_PROPERTIES: LazyLock<Arc<grid::JSONPool<admin_types::ServerProperties>>> = LazyLock::new(grid::new_json_pool::<admin_types::ServerProperties>);

pub static ADMIN_TYPES_STORAGE_INFO: LazyLock<Arc<grid::JSONPool<admin_types::StorageInfo>>> = LazyLock::new(grid::new_json_pool::<admin_types::StorageInfo>);

pub static ADMIN_TYPES_SYS_CONFIG: LazyLock<Arc<grid::JSONPool<admin_types::SysConfig>>> = LazyLock::new(grid::new_json_pool::<admin_types::SysConfig>);

pub static ADMIN_TYPES_SYS_ERRORS: LazyLock<Arc<grid::JSONPool<admin_types::SysErrors>>> = LazyLock::new(grid::new_json_pool::<admin_types::SysErrors>);

pub static ADMIN_TYPES_SYS_SERVICES: LazyLock<Arc<grid::JSONPool<admin_types::SysServices>>> = LazyLock::new(grid::new_json_pool::<admin_types::SysServices>);

pub static DELETE_BUCKET_METADATA_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_DELETE_BUCKET_METADATA, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static DELETE_BUCKET_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_DELETE_BUCKET, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static DELETE_POLICY_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_DELETE_POLICY, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static DELETE_SVC_ACT_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_DELETE_SERVICE_ACCOUNT, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static DELETE_USER_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_DELETE_USER, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static GET_ALL_BUCKET_STATS_RPC: LazyLock<grid::SingleHandler<grid::MSS, BucketStatsMap>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, BucketStatsMap>(grid::HANDLER_GET_ALL_BUCKET_STATS, Arc::new(grid::new_mss), Arc::new(BucketStatsMap::default)));

pub static GET_BACKGROUND_HEAL_STATUS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::BgHealState>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::BgHealState>>(grid::HANDLER_BACKGROUND_HEAL_STATUS, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_BG_HEAL_STATE.new_json())));

pub static GET_BANDWIDTH_RPC: LazyLock<grid::SingleHandler<grid::URLValues, bandwidth::BucketBandwidthReport>> = LazyLock::new(|| grid::new_single_handler::<grid::URLValues, bandwidth::BucketBandwidthReport>(grid::HANDLER_GET_BANDWIDTH, Arc::new(grid::new_url_values), Arc::new(bandwidth::BucketBandwidthReport::default)));

pub static GET_BUCKET_STATS_RPC: LazyLock<grid::SingleHandler<grid::MSS, BucketStats>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, BucketStats>(grid::HANDLER_GET_BUCKET_STATS, Arc::new(grid::new_mss), Arc::new(BucketStats::default)));

pub static GET_CP_US_HANDLER: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::CPUs>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::CPUs>>(grid::HANDLER_GET_CP_US, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_CP_US.new_json())));

pub static GET_MEM_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::MemInfo>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::MemInfo>>(grid::HANDLER_GET_MEM_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_MEM_INFO.new_json())));

pub static GET_NET_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::NetInfo>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::NetInfo>>(grid::HANDLER_GET_NET_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_NET_INFO.new_json())));

pub static GET_OS_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::OSInfo>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::OSInfo>>(grid::HANDLER_GET_OS_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_OS_INFO.new_json())));

pub static GET_PARTITIONS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::Partitions>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::Partitions>>(grid::HANDLER_GET_PARTITIONS, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_PARTITIONS.new_json())));

pub static GET_PROC_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::ProcInfo>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::ProcInfo>>(grid::HANDLER_GET_PROC_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_PROC_INFO.new_json())));

pub static GET_SYS_CONFIG_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::SysConfig>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::SysConfig>>(grid::HANDLER_GET_SYS_CONFIG, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_SYS_CONFIG.new_json())));

pub static GET_SYS_ERRORS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::SysErrors>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::SysErrors>>(grid::HANDLER_GET_SYS_ERRORS, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_SYS_ERRORS.new_json())));

pub static GET_SYS_SERVICES_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::SysServices>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::SysServices>>(grid::HANDLER_GET_SYS_SERVICES, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_SYS_SERVICES.new_json())));

pub static HEAD_BUCKET_RPC: LazyLock<grid::SingleHandler<grid::MSS, VolInfo>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, VolInfo>(grid::HANDLER_HEAD_BUCKET, Arc::new(grid::new_mss), Arc::new(VolInfo::default)));

pub static HEAL_BUCKET_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::HealResultItem>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::HealResultItem>>(grid::HANDLER_HEAL_BUCKET, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_HEAL_RESULT_ITEM.new_json())));

pub static LIST_BUCKETS_RPC: LazyLock<grid::SingleHandler<BucketOptions, grid::Array<BucketInfo>>> = LazyLock::new(|| grid::new_single_handler::<BucketOptions, grid::Array<BucketInfo>>(grid::HANDLER_LIST_BUCKETS, Arc::new(BucketOptions::default), Arc::new(|| AO_BUCKET_INFO.new())));

pub static LOAD_BUCKET_METADATA_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_BUCKET_METADATA, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static LOAD_GROUP_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_GROUP, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static LOAD_POLICY_MAPPING_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_POLICY_MAPPING, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static LOAD_POLICY_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_POLICY, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static LOAD_REBALANCE_META_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_REBALANCE_META, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static LOAD_SVC_ACT_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_SERVICE_ACCOUNT, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static LOAD_TRANSITION_TIER_CONFIG_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_TRANSITION_TIER_CONFIG, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static LOAD_USER_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_LOAD_USER, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)).ignore_nil_conn());

pub static LOCAL_STORAGE_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::StorageInfo>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::StorageInfo>>(grid::HANDLER_STORAGE_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_STORAGE_INFO.new_json())));

pub static MAKE_BUCKET_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_MAKE_BUCKET, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static RELOAD_POOL_META_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_RELOAD_POOL_META, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static RELOAD_SITE_REPLICATION_CONFIG_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_RELOAD_SITE_REPLICATION_CONFIG, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static SERVER_INFO_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::JSON<admin_types::ServerProperties>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::JSON<admin_types::ServerProperties>>(grid::HANDLER_SERVER_INFO, Arc::new(grid::new_mss), Arc::new(|| ADMIN_TYPES_SERVER_PROPERTIES.new_json())));

pub static SIGNAL_SERVICE_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_SIGNAL_SERVICE, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static STOP_REBALANCE_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_STOP_REBALANCE, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static CLEANUP_UPLOAD_ID_CACHE_META_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::NoPayload>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::NoPayload>(grid::HANDLER_CLEAR_UPLOAD_ID, Arc::new(grid::new_mss), Arc::new(grid::new_no_payload)));

pub static RESTORE_CAPABILITY_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::MSS>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::MSS>(grid::HANDLER_RESTORE_CAPABILITY, Arc::new(grid::new_mss), Arc::new(grid::new_mss)));

pub static CONSOLE_LOG_RPC: LazyLock<grid::StreamTypeHandler<grid::MSS, grid::Bytes>> = LazyLock::new(|| grid::new_stream::<grid::MSS, grid::Bytes>(grid::HANDLER_CONSOLE_LOG, Arc::new(grid::new_mss), Arc::new(grid::new_bytes)).with_out_capacity(100));
