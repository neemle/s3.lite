use std::future::Future;
use std::sync::Arc;

use s3lite_admin_types::HealOpts;
use s3lite_grid::internal::grid::{self, HandlerID};
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_proto::cmd::peer_s3_common::{
    PEER_S3_BUCKET, PEER_S3_BUCKET_DELETED, PEER_S3_BUCKET_DRY_RUN, PEER_S3_BUCKET_FORCE_CREATE,
    PEER_S3_BUCKET_FORCE_DELETE,
};
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_START_REBALANCE, PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_TEMP,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::endpoint::Node;
use s3lite_types::cmd::{BucketInfo, StorageError, VolInfo};
use s3lite_types::reloc::iam::REG_USER;
use serde_json::json;
use tokio::io::DuplexStream;

use super::peer_grid_tests::{ConnectedHost, diagnostic, peer_client};
use super::{GridPeer, grid_request};
use crate::cmd::new_peer_s3_client;

fn fields(request: &[u8]) -> grid::MSS {
    let mut fields = grid::new_mss();
    assert!(fields.unmarshal_msg(request).unwrap().is_empty());
    fields
}

async fn notice(
    wire: &mut DuplexStream,
    call: impl Future<Output = anyhow::Result<()>>,
    handler: HandlerID,
    arguments: &[(&str, &str)],
) {
    let (result, request) = grid_request(wire, call, handler, None, Ok(Vec::new())).await;
    result.unwrap();
    let fields = fields(&request);
    for (name, value) in arguments {
        assert_eq!(fields.get_value(name), *value, "handler {handler:?}, {name}");
    }
}

mod notifications_account_tests;
mod bucket_grid_tests;
