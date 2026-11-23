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

/// What a peer REST call sends besides its method: the query values and an optional body of `length` bytes (-1 when
/// unknown).
pub struct PeerRequest {
    pub values: Option<url::Values>,
    pub body: Option<rest::RequestBody>,
    pub length: i64,
}

impl PeerRequest {
/// A request without query values and without a body.
    pub fn empty() -> Self {
        Self { values: None, body: None, length: -1 }
    }

/// A request that carries query values only.
    pub fn query(values: url::Values) -> Self {
        Self { values: Some(values), ..Self::empty() }
    }

/// The same request with a body of unknown length.
    pub fn with_body(self, body: rest::RequestBody) -> Self {
        Self { body: Some(body), ..self }
    }
}
