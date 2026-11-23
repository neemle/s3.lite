//! PORT OF go-src/internal/grid/handlers.go (909 lines)

#![warn(unused_must_use)]

mod constants_handler;
mod constants_handler_2;
mod handler_id_impls;
mod remote_err;
mod remote_err_2;
mod single_handler_fn;
mod stream_handler_fn;
mod stream_handler;
mod sub_handler_id;
mod grid_ctx_error;
mod handlers;
mod round_tripper;
mod single_handler;
mod requester;
mod stream_type_handler;
mod typed_stream;
mod streamer;

pub use constants_handler::{
    HANDLER_BACKGROUND_HEAL_STATUS, HANDLER_CHECK_PARTS3, HANDLER_CLEAR_UPLOAD_ID,
    HANDLER_CONSOLE_LOG, HANDLER_DELETE_BUCKET, HANDLER_DELETE_BUCKET_METADATA,
    HANDLER_DELETE_FILE, HANDLER_DELETE_POLICY, HANDLER_DELETE_SERVICE_ACCOUNT,
    HANDLER_DELETE_USER, HANDLER_DELETE_VERSION, HANDLER_DISK_INFO, HANDLER_GET_ALL_BUCKET_STATS,
    HANDLER_GET_BANDWIDTH, HANDLER_GET_BUCKET_STATS, HANDLER_GET_CP_US,
    HANDLER_GET_LAST_DAY_TIER_STATS, HANDLER_GET_LOCKS, HANDLER_GET_MEM_INFO,
    HANDLER_GET_METACACHE_LISTING, HANDLER_GET_METRICS, HANDLER_GET_NET_INFO, HANDLER_GET_OS_INFO,
    HANDLER_GET_PARTITIONS, HANDLER_GET_PEER_BUCKET_METRICS, HANDLER_GET_PEER_METRICS,
    HANDLER_GET_PROC_INFO, HANDLER_GET_RESOURCE_METRICS, HANDLER_GET_SR_METRICS,
    HANDLER_GET_SYS_CONFIG, HANDLER_GET_SYS_ERRORS, HANDLER_GET_SYS_SERVICES, HANDLER_HEAD_BUCKET,
    HANDLER_HEAL_BUCKET, HANDLER_INVALID, HANDLER_LAST, HANDLER_LIST_BUCKETS, HANDLER_LIST_DIR,
    HANDLER_LOAD_BUCKET_METADATA, HANDLER_LOAD_GROUP, HANDLER_LOAD_POLICY,
    HANDLER_LOAD_POLICY_MAPPING, HANDLER_LOAD_REBALANCE_META, HANDLER_LOAD_SERVICE_ACCOUNT,
    HANDLER_LOAD_TRANSITION_TIER_CONFIG, HANDLER_LOAD_USER, HANDLER_LOCK_FORCE_UNLOCK,
    HANDLER_LOCK_LOCK, HANDLER_LOCK_REFRESH, HANDLER_LOCK_R_LOCK, HANDLER_LOCK_R_UNLOCK,
    HANDLER_LOCK_UNLOCK, HANDLER_MAKE_BUCKET, HANDLER_NS_SCANNER, HANDLER_READ_ALL,
    HANDLER_READ_VERSION, HANDLER_READ_XL, HANDLER_RELOAD_POOL_META,
    HANDLER_RELOAD_SITE_REPLICATION_CONFIG, HANDLER_RENAME_DATA2, HANDLER_RENAME_DATA_INLINE,
    HANDLER_RENAME_FILE, HANDLER_RENAME_PART, HANDLER_RESTORE_CAPABILITY, HANDLER_SERVER_INFO,
    HANDLER_SERVER_VERIFY, HANDLER_SIGNAL_SERVICE, HANDLER_STAT_VOL, HANDLER_STOP_REBALANCE,
    HANDLER_STORAGE_INFO, HANDLER_TEST, HANDLER_TEST2, HANDLER_TRACE,
    HANDLER_UPDATE_METACACHE_LISTING, HANDLER_UPDATE_METADATA, HANDLER_WALK_DIR,
    HANDLER_WRITE_ALL, HANDLER_WRITE_METADATA,
};
pub(crate) use constants_handler::{HANDLER_CHECK_PARTS, HANDLER_CHECK_PARTS2, HANDLER_LISTEN, HANDLER_RENAME_DATA};
pub(crate) use constants_handler_2::{
    BOOTSTRAP_PREFIX, HANDLER_PREFIXES, HEAL_PREFIX, LOCK_PREFIX, PEER_PREFIX, PEER_PREFIX_S3,
    STORAGE_PREFIX,
};
pub use remote_err::RemoteErr;
pub use remote_err_2::{
    is_remote_err, make_sub_handler_id, new_np_err, new_remote_err, new_remote_err_string,
    new_single_handler, new_stream,
};
pub(crate) use remote_err_2::{make_zero_sub_handler_id, recycle_func};
pub use single_handler_fn::SingleHandlerFn;
pub use stream_handler_fn::StreamHandlerFn;
pub use stream_handler::StreamHandler;
pub use sub_handler_id::SubHandlerID;
pub use grid_ctx_error::GridCtxError;
pub use handlers::Handlers;
pub use round_tripper::RoundTripper;
pub use single_handler::SingleHandler;
pub use requester::Requester;
pub use stream_type_handler::StreamTypeHandler;
pub use typed_stream::TypedStream;
pub use streamer::Streamer;
pub use s3lite_ctx::Ctx;

use remote_err_2::{with_trace_param};
