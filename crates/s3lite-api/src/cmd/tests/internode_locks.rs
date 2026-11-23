//! The lock server of a node and the start-up check of a peer against it, over the grids of the node: the dsync client of a peer
//! takes, refreshes and releases locks, and a node that has not started compares its configuration with the one of its peers.
use super::internode_rig::{Rig, UNREACHABLE_HOST};
use crate::cmd::{node, resource};
use crate::cmd::bootstrap_peer_server::{BootstrapRESTClient, get_server_system_cfg, verify_server_system_config};
use s3lite_config::internal::config;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::cmd::lock_rest_client::{
    LOCK_RPCR_LOCK, LOCK_RPCR_UNLOCK, LOCK_RPC_FORCE_UNLOCK, LOCK_RPC_LOCK, LOCK_RPC_REFRESH,
    LOCK_RPC_UNLOCK,
};
use s3lite_rpc_client::cmd::peer_rest_client::as_requester;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{AppState, TierConfigEditing, pools};
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::dsync::{self, LockArgs};
use crate::internal::grid;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::time::Duration;

fn lock_of(uid: &str, resource: &str) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: vec![resource.to_string()], owner: "peer".to_string(), quorum: Some(1), ..Default::default() }
}

async fn ask(rig: &Rig, rpc: &grid::SingleHandler<LockArgs, dsync::LockResp>, args: LockArgs) -> dsync::LockResp {
    let connection = Some(rig.lock_connection());
    rpc.call(grid::Ctx::background(), as_requester(&connection), args).await.expect("the answer of the lock server")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_takes_refreshes_and_releases_locks_of_the_node() {
    let rig = Rig::start("internode-locks").await;
    assert_eq!(ask(&rig, &LOCK_RPC_LOCK, lock_of("a", "bucket/object")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPC_LOCK, lock_of("b", "bucket/object")).await.code, dsync::RESP_LOCK_CONFLICT);
    assert_eq!(ask(&rig, &LOCK_RPCR_LOCK, lock_of("b", "bucket/object")).await.code, dsync::RESP_LOCK_CONFLICT);
    assert_eq!(ask(&rig, &LOCK_RPC_REFRESH, lock_of("a", "bucket/object")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPC_REFRESH, lock_of("nobody", "bucket/object")).await.code, dsync::RESP_LOCK_NOT_FOUND);
    assert_eq!(ask(&rig, &LOCK_RPC_UNLOCK, lock_of("a", "bucket/object")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPCR_LOCK, lock_of("c", "bucket/object")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPCR_UNLOCK, lock_of("c", "bucket/object")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPC_LOCK, lock_of("d", "bucket/other")).await.code, dsync::RESP_OK);
    assert_eq!(ask(&rig, &LOCK_RPC_FORCE_UNLOCK, lock_of("d", "bucket/other")).await.code, dsync::RESP_OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lock_request_for_too_many_resources_is_answered_with_the_error() {
    let rig = Rig::start("internode-locks-many").await;
    let many = LockArgs { resources: (0..1001).map(|number| format!("bucket/object-{number}")).collect(), ..lock_of("a", "") };
    let answer = ask(&rig, &LOCK_RPC_LOCK, many).await;
    assert_eq!(answer.code, dsync::RESP_ERR);
    assert!(answer.err.contains("more than"), "{}", answer.err);
}

/// Two drives of this node, two on the node the peer reaches, one on a host nobody serves and one on a host the grid does not know.
fn pools_with(rig: &Rig) -> EndpointServerPools {
    let arguments = vec![
        "http://127.0.0.1:9000/tmp/s3lite-boot-d1".to_string(),
        "http://127.0.0.1:9000/tmp/s3lite-boot-d2".to_string(),
        format!("http://{}/data1", rig.address()),
        format!("http://{}/data2", rig.address()),
        format!("{UNREACHABLE_HOST}/data"),
        "http://192.0.2.77:9000/data".to_string(),
    ];
    let layout = PoolDisksLayout { cmdline: arguments.join(" "), layout: vec![arguments] };
    create_server_endpoints("127.0.0.1:9000", &[layout], false, &EndpointCtx::default()).expect("endpoints").0
}

fn unstarted_node() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_has_not_started_checks_its_configuration_against_a_peer() {
    // SAFETY: the same value as the other tests of the reports of a node set, so that the compared environment does not move.
    unsafe { std::env::set_var("S3LITE_KE_BOOT_PROBE", "probe") };
    let rig = Rig::start("internode-bootstrap").await;
    let pools = pools_with(&rig);
    *rig.node.app.cells.rt.endpoints.write() = pools.clone();
    let node = unstarted_node();
    // Other tests switch the lookup of the environment off for a while: the two reports must be made while it is on.
    let _environment = crate::pkg::env::lock_set_env();
    let connection = rig.peer_grid.connection(&rig.grid_host).expect("the connection to the peer");
    let client = BootstrapRESTClient { grid_conn: connection };
    let config = get_server_system_cfg(&pools, &node.cells.rt.sys_dirs(), node.cells.rt.meta_prefix());
    client.verify(node, &Ctx::background(), &config).await.expect("equal configurations");

    let mut other = config.clone();
    other.n_endpoints += 1;
    let refused = client.verify(node, &Ctx::background(), &other).await.expect_err("a different number of endpoints");
    assert!(refused.to_string().contains("Expected number of endpoints"), "{refused}");
    assert!(client.verify(rig.node.app, &Ctx::background(), &other).await.is_ok(), "a node that has started is not asked");

    let ctx = Ctx::background().with_timeout(Duration::from_secs(10));
    verify_server_system_config(node, &ctx, &pools, &rig.peer_grid).await.expect("half of the peers have the same configuration");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_peers_disagree_keeps_waiting_and_says_so() {
    let rig = Rig::start("internode-bootstrap-mismatch").await;
    let pools = pools_with(&rig);
    let node = unstarted_node();
    let ctx = Ctx::background().with_timeout(Duration::from_secs(4));
    let verified = verify_server_system_config(node, &ctx, &pools, &rig.peer_grid).await;
    let error = verified.expect_err("the peer has other endpoints than this node");
    assert!(error.to_string().to_lowercase().contains("deadline") || error.to_string().to_lowercase().contains("cancel"), "{error}");
}
