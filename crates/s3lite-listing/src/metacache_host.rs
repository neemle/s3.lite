//! The host of the listing cache (`s3lite_metacache::MetacacheHost`): the debug switch, the object layer, the bucket
//! configuration systems and the lifecycle / replication trigger of the process, read from the state the host was
//! built over on every call, because statics and services do not move into a library crate. One value serves every
//! manager and every listing; nothing is installed process-wide. The node's manager is built over
//! [`metacacheOf`] (`infra.metacache`, installed while the process state is wired); tests build their own
//! manager over their own host.
#![warn(unused_must_use)]
use std::sync::Arc;
use s3lite_service_core::cmd::ErasureServerPools;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_types::cmd::MetaDecrypter;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use s3lite_service_core::cmd::RootMetacacheHost;
use s3lite_service_core::cmd::SERVER_DEBUG_LOG;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_service_core::cmd::trigger_expiry_and_repl;
use s3lite_ctx::Ctx;
use s3lite_metacache::{BucketListingMeta, DeleteAllSupport, MetacacheHost};




