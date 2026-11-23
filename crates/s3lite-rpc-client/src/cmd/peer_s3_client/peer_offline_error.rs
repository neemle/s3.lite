use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Node;
use std::sync::Arc;
use crate::internal::grid;
use s3lite_ports::ports::cluster::PeerS3Client;
use crate::cmd::peer_rest_client::{
    DELETE_BUCKET_RPC, HEAD_BUCKET_RPC, HEAL_BUCKET_RPC, LIST_BUCKETS_RPC, MAKE_BUCKET_RPC,
};
use crate::cmd::storage_rest_client::to_storage_err;
use crate::logging::bug_log_if;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_proto::cmd::peer_s3_common::{
    PEER_S3_BUCKET, PEER_S3_BUCKET_DELETED, PEER_S3_BUCKET_DRY_RUN, PEER_S3_BUCKET_FORCE_CREATE,
    PEER_S3_BUCKET_FORCE_DELETE,
};
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::bucket_options::BucketOptions;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use async_trait::async_trait;
use crate::admin_types;
use s3lite_ctx::Ctx;

// A peer that is marked offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PeerOfflineError {
    #[error("peer is offline")]
    PeerOffline,
}
