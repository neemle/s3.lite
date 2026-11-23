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
use crate::cmd::peer_s3_client::remote_peer_s3_client::RemotePeerS3Client;

// healBucketPeerMSS encodes the bucket heal options a peer applies to its
// local drives. Peers that predate the dry-run key ignore it.
pub(crate) fn heal_bucket_peer_mss(bucket: &str, options: &admin_types::HealOpts) -> grid::MSS {
    grid::new_mss_with(HashMap::from([
        (PEER_S3_BUCKET.to_string(), bucket.to_string()),
        (PEER_S3_BUCKET_DELETED.to_string(), options.remove.to_string()),
        (PEER_S3_BUCKET_DRY_RUN.to_string(), options.dry_run.to_string()),
    ]))
}

// Returns a peer S3 client.
pub fn new_peer_s3_client(node: Node, host: Arc<dyn RpcClientHost>) -> Arc<dyn PeerS3Client> {
    Arc::new(RemotePeerS3Client {
        grid_conn: lazy_peer_grid_conn(node.clone(), host.clone()),
        node,
        pools: parking_lot::Mutex::new(Vec::new()),
        host,
    })
}

// lazyPeerGridConn returns the function that finds the grid connection of a peer when the grid is initialized.
// When the peer client is created, the grid connection is likely not yet initialized.
fn lazy_peer_grid_conn(node: Node, host: Arc<dyn RpcClientHost>) -> Box<dyn Fn() -> Option<Arc<grid::Connection>> + Send + Sync> {
    let grid_conn: Arc<arc_swap::ArcSwapOption<grid::Connection>> = Arc::new(arc_swap::ArcSwapOption::const_empty());
    Box::new(move || {
        if node.grid_host == "" {
            bug_log_if(&Ctx::default(), Some(&anyhow!("gridHost is empty for peer {}", node.host)), &[&(node.host.clone() + ":gridHost")]);
            return None;
        }
        let gc = grid_conn.load_full();
        if gc.is_some() {
            return gc;
        }
        let gm = host.grid()?;
        let gc = gm.connection(&node.grid_host);
        if gc.is_none() {
            bug_log_if(&Ctx::default(), Some(&anyhow!("gridHost {} not found for peer {}", node.grid_host, node.host)), &[&(node.host.clone() + ":gridHost")]);
            return None;
        }
        grid_conn.store(gc.clone());
        gc
    })
}
