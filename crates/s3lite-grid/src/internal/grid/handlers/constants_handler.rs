use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::types::{MSS, NoPayload, Recycler, URLValues};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::connection::grid_log_once_if;
use crate::internal::grid::grid::ERR_DISCONNECTED;
use crate::internal::grid::manager::Manager;
use crate::internal::grid::trace::TraceParam;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::Bytes;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::bpool;
use std::any::Any;
use crate::internal::grid::stream::Stream;

// HandlerID is a handler identifier.
// It is used to determine request routing on the server.
// Handlers can be registered with a static subroute.
// Do NOT remove or change the order of existing handlers.
// handlerInvalid is reserved to check for uninitialized values.
pub const HANDLER_INVALID: HandlerID = HandlerID(0);

pub const HANDLER_LOCK_LOCK: HandlerID = HandlerID(1);

pub const HANDLER_LOCK_R_LOCK: HandlerID = HandlerID(2);

pub const HANDLER_LOCK_UNLOCK: HandlerID = HandlerID(3);

pub const HANDLER_LOCK_R_UNLOCK: HandlerID = HandlerID(4);

pub const HANDLER_LOCK_REFRESH: HandlerID = HandlerID(5);

pub const HANDLER_LOCK_FORCE_UNLOCK: HandlerID = HandlerID(6);

pub const HANDLER_WALK_DIR: HandlerID = HandlerID(7);

pub const HANDLER_STAT_VOL: HandlerID = HandlerID(8);

pub const HANDLER_DISK_INFO: HandlerID = HandlerID(9);

pub const HANDLER_NS_SCANNER: HandlerID = HandlerID(10);

pub const HANDLER_READ_XL: HandlerID = HandlerID(11);

pub const HANDLER_READ_VERSION: HandlerID = HandlerID(12);

pub const HANDLER_DELETE_FILE: HandlerID = HandlerID(13);

pub const HANDLER_DELETE_VERSION: HandlerID = HandlerID(14);

pub const HANDLER_UPDATE_METADATA: HandlerID = HandlerID(15);

pub const HANDLER_WRITE_METADATA: HandlerID = HandlerID(16);

pub(crate) const HANDLER_CHECK_PARTS: HandlerID = HandlerID(17);

pub(crate) const HANDLER_RENAME_DATA: HandlerID = HandlerID(18);

pub const HANDLER_RENAME_FILE: HandlerID = HandlerID(19);

pub const HANDLER_READ_ALL: HandlerID = HandlerID(20);

pub const HANDLER_SERVER_VERIFY: HandlerID = HandlerID(21);

pub const HANDLER_TRACE: HandlerID = HandlerID(22);

pub(crate) const HANDLER_LISTEN: HandlerID = HandlerID(23);

pub const HANDLER_DELETE_BUCKET_METADATA: HandlerID = HandlerID(24);

pub const HANDLER_LOAD_BUCKET_METADATA: HandlerID = HandlerID(25);

pub const HANDLER_RELOAD_SITE_REPLICATION_CONFIG: HandlerID = HandlerID(26);

pub const HANDLER_RELOAD_POOL_META: HandlerID = HandlerID(27);

pub const HANDLER_STOP_REBALANCE: HandlerID = HandlerID(28);

pub const HANDLER_LOAD_REBALANCE_META: HandlerID = HandlerID(29);

pub const HANDLER_LOAD_TRANSITION_TIER_CONFIG: HandlerID = HandlerID(30);

pub const HANDLER_DELETE_POLICY: HandlerID = HandlerID(31);

pub const HANDLER_LOAD_POLICY: HandlerID = HandlerID(32);

pub const HANDLER_LOAD_POLICY_MAPPING: HandlerID = HandlerID(33);

pub const HANDLER_DELETE_SERVICE_ACCOUNT: HandlerID = HandlerID(34);

pub const HANDLER_LOAD_SERVICE_ACCOUNT: HandlerID = HandlerID(35);

pub const HANDLER_DELETE_USER: HandlerID = HandlerID(36);

pub const HANDLER_LOAD_USER: HandlerID = HandlerID(37);

pub const HANDLER_LOAD_GROUP: HandlerID = HandlerID(38);

pub const HANDLER_HEAL_BUCKET: HandlerID = HandlerID(39);

pub const HANDLER_MAKE_BUCKET: HandlerID = HandlerID(40);

pub const HANDLER_HEAD_BUCKET: HandlerID = HandlerID(41);

pub const HANDLER_DELETE_BUCKET: HandlerID = HandlerID(42);

pub const HANDLER_GET_METRICS: HandlerID = HandlerID(43);

pub const HANDLER_GET_RESOURCE_METRICS: HandlerID = HandlerID(44);

pub const HANDLER_GET_MEM_INFO: HandlerID = HandlerID(45);

pub const HANDLER_GET_PROC_INFO: HandlerID = HandlerID(46);

pub const HANDLER_GET_OS_INFO: HandlerID = HandlerID(47);

pub const HANDLER_GET_PARTITIONS: HandlerID = HandlerID(48);

pub const HANDLER_GET_NET_INFO: HandlerID = HandlerID(49);

pub const HANDLER_GET_CP_US: HandlerID = HandlerID(50);

pub const HANDLER_SERVER_INFO: HandlerID = HandlerID(51);

pub const HANDLER_GET_SYS_CONFIG: HandlerID = HandlerID(52);

pub const HANDLER_GET_SYS_SERVICES: HandlerID = HandlerID(53);

pub const HANDLER_GET_SYS_ERRORS: HandlerID = HandlerID(54);

pub const HANDLER_GET_ALL_BUCKET_STATS: HandlerID = HandlerID(55);

pub const HANDLER_GET_BUCKET_STATS: HandlerID = HandlerID(56);

pub const HANDLER_GET_SR_METRICS: HandlerID = HandlerID(57);

pub const HANDLER_GET_PEER_METRICS: HandlerID = HandlerID(58);

pub const HANDLER_GET_METACACHE_LISTING: HandlerID = HandlerID(59);

pub const HANDLER_UPDATE_METACACHE_LISTING: HandlerID = HandlerID(60);

pub const HANDLER_GET_PEER_BUCKET_METRICS: HandlerID = HandlerID(61);

pub const HANDLER_STORAGE_INFO: HandlerID = HandlerID(62);

pub const HANDLER_CONSOLE_LOG: HandlerID = HandlerID(63);

pub const HANDLER_LIST_DIR: HandlerID = HandlerID(64);

pub const HANDLER_GET_LOCKS: HandlerID = HandlerID(65);

pub const HANDLER_BACKGROUND_HEAL_STATUS: HandlerID = HandlerID(66);

pub const HANDLER_GET_LAST_DAY_TIER_STATS: HandlerID = HandlerID(67);

pub const HANDLER_SIGNAL_SERVICE: HandlerID = HandlerID(68);

pub const HANDLER_GET_BANDWIDTH: HandlerID = HandlerID(69);

pub const HANDLER_WRITE_ALL: HandlerID = HandlerID(70);

pub const HANDLER_LIST_BUCKETS: HandlerID = HandlerID(71);

pub const HANDLER_RENAME_DATA_INLINE: HandlerID = HandlerID(72);

pub const HANDLER_RENAME_DATA2: HandlerID = HandlerID(73);

pub(crate) const HANDLER_CHECK_PARTS2: HandlerID = HandlerID(74);

pub const HANDLER_RENAME_PART: HandlerID = HandlerID(75);

pub const HANDLER_CLEAR_UPLOAD_ID: HandlerID = HandlerID(76);

pub const HANDLER_CHECK_PARTS3: HandlerID = HandlerID(77);

pub const HANDLER_RESTORE_CAPABILITY: HandlerID = HandlerID(78);

// Add more above here ^^^
// If all handlers are used, the type of Handler can be changed.
// Handlers have no versioning, so non-compatible handler changes must result in new IDs.
pub const HANDLER_TEST: HandlerID = HandlerID(79);

pub const HANDLER_TEST2: HandlerID = HandlerID(80);

pub const HANDLER_LAST: HandlerID = HandlerID(81);
