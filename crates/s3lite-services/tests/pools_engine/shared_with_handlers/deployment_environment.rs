use crate::env::*;
use s3lite_services::prelude::*;
use s3lite_services::s3_client as s3client;
use s3lite_admin_types as admin_types;
use anyhow::{Error, anyhow};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::pkg::env;
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3lite_services::cmd::{
    AppState, ExpiryBatch, ILM_INCOMPLETE_ERROR, ORCHESTRATED, ServerHTTPAPIStats,
    ServerHTTPStats, ServerProperties, UserAgent, VERSION, ZipIn, bootstrap_trace,
    bootstrap_trace_msg, bosh_marker_present, bucket_drive_state, config_retriable_errors,
    container_marker_present, copy_rewrites_object_data, delete_object_versions, get_helm_version,
    get_user_agent, heal_bucket_local, host_stats, is_dcos, is_kubernetes, is_pcf_tile,
    is_remote_tagging_not_found, is_source_build, list_buckets_local, make_bucket_local,
    multipart_checksum_type, parse_request_token, prepare_multipart_checksum_reader,
    recreate_missing_bucket, srv_version_to_release_time,
};
use std::sync::Arc;
use s3lite_types::cmd::{BucketOptions, InsufficientReadQuorum, StorageError};
use s3lite_etcd::cmd::ConfigError;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectOptions};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use s3lite_types::domain::types::{ErasureError, PeerError};
use std::collections::HashMap;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
use crate::object_pool::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::CopyObjectPlan;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use crate::shared_with_handlers::constants::DEPLOYMENT_VARIABLES;

pub(super) struct DeploymentEnvironment {
    pub(super) _serialized: parking_lot::MutexGuard<'static, ()>,
}

impl DeploymentEnvironment {
/// Only the given variables are set of the ones the deployment checks read.
    pub(super) fn with(variables: &[(&str, &str)]) -> DeploymentEnvironment {
        let serialized = env::lock_set_env();
        // The decision of an orchestrated process is taken once; take it before the variables change.
        let _ = *ORCHESTRATED;
        // SAFETY: the variables are read by the deployment checks only, and the lock above serializes the tests that set them.
        unsafe {
            for name in DEPLOYMENT_VARIABLES {
                std::env::remove_var(name);
            }
            for (name, value) in variables {
                std::env::set_var(name, value);
            }
        }
        DeploymentEnvironment { _serialized: serialized }
    }
}

impl Drop for DeploymentEnvironment {
    fn drop(&mut self) {
        // SAFETY: as in `with`: the lock is still held.
        unsafe {
            for name in DEPLOYMENT_VARIABLES {
                std::env::remove_var(name);
            }
        }
    }
}
