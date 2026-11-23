//! The lock client through the `NetLocker` trait the lock quorum uses, the defaults of the host and the log wrappers.
use crate::common::env;
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, LockResp, NetLocker};
use s3lite_grid::internal::grid::{self, setup_test_grid, RemoteErr, TestGrid};
use anyhow::anyhow;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::lock_rest_client::{
    LOCK_RPCR_LOCK, LOCK_RPCR_UNLOCK, LOCK_RPC_FORCE_UNLOCK, LOCK_RPC_LOCK, LOCK_RPC_REFRESH,
    LOCK_RPC_UNLOCK, LockRESTClient, newlock_rest_client,
};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_client::logging::{bug_log_if, peers_log_if};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

fn args() -> LockArgs {
    LockArgs { uid: "u".into(), resources: vec!["bucket/obj".into()], owner: "node".into(), source: "test".into(), quorum: Some(2) }
}

/// The answer code the far node sends and the grant the lock calls must derive from it (`None`: an error).
const ANSWERS: [(u8, Option<bool>); 5] = [
    (s3lite_dsync::RESP_OK, Some(true)),
    (s3lite_dsync::RESP_LOCK_CONFLICT, Some(false)),
    (s3lite_dsync::RESP_LOCK_NOT_FOUND, Some(false)),
    (s3lite_dsync::RESP_LOCK_NOT_INITIALIZED, None),
    (99, None),
];

/// Registers on the far node a handler for every lock call that answers with the current `code`.
fn register_code_handlers(grid: &TestGrid, code: &Arc<Mutex<(u8, String)>>) {
    for rpc in [&LOCK_RPC_LOCK, &LOCK_RPCR_LOCK, &LOCK_RPC_UNLOCK, &LOCK_RPCR_UNLOCK, &LOCK_RPC_REFRESH, &LOCK_RPC_FORCE_UNLOCK] {
        let current = code.clone();
        rpc.register_handler(
            &grid.managers[1],
            Arc::new(move |_: &mut LockArgs| {
                let (code, err) = current.lock().unwrap().clone();
                (LockResp { code, err }, None::<RemoteErr>)
            }),
            &[],
        )
        .unwrap();
    }
}

/// The results of the six lock calls of the quorum interface.
async fn all_lock_results(locker: &dyn NetLocker, ctx: &CancellationToken) -> Vec<anyhow::Result<bool>> {
    vec![
        locker.lock_exclusive(ctx.clone(), args()).await,
        locker.r_lock(ctx.clone(), args()).await,
        locker.unlock_exclusive(ctx.clone(), args()).await,
        locker.r_unlock(ctx.clone(), args()).await,
        locker.refresh(ctx.clone(), args()).await,
        locker.force_unlock(ctx.clone(), args()).await,
    ]
}

/// One result of a lock call for the answer code `answer`: the grant `want`, or an error.
fn assert_lock_result(result: anyhow::Result<bool>, answer: u8, want: Option<bool>) {
    match want {
        Some(granted) => assert_eq!(result.unwrap(), granted),
        None if answer == s3lite_dsync::RESP_LOCK_NOT_INITIALIZED => assert!(result.is_err()),
        None => assert_eq!(result.unwrap_err().to_string(), "server says no"),
    }
}

/// Makes the far node answer with `answer` and checks the result of every lock call.
async fn assert_answer_code(locker: &dyn NetLocker, ctx: &CancellationToken, code: &Arc<Mutex<(u8, String)>>, answer: u8, want: Option<bool>) {
    *code.lock().unwrap() = (answer, "server says no".to_string());
    for result in all_lock_results(locker, ctx).await {
        assert_lock_result(result, answer, want);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_lock_call_of_the_quorum_interface_reads_the_answer_code() {
    env();
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    connection.wait_for_connect(Ctx::background()).await.unwrap();
    let locker: Box<dyn NetLocker> = Box::new(LockRESTClient { connection: Some(connection) });
    let code = Arc::new(Mutex::new((s3lite_dsync::RESP_OK, String::new())));
    register_code_handlers(&grid, &code);
    let ctx = CancellationToken::new();
    for (answer, want) in ANSWERS {
        assert_answer_code(&*locker, &ctx, &code, answer, want).await;
    }
    assert!(locker.is_online() && !locker.is_local());
    assert_eq!(locker.string(), grid.hosts[1]);
    locker.close().unwrap();
    grid.cleanup();
}

#[tokio::test]
async fn a_lock_client_without_a_connection_is_offline_and_its_calls_fail() {
    let locker: Box<dyn NetLocker> = Box::new(LockRESTClient { connection: None });
    assert!(!locker.is_online());
    assert_eq!(locker.string(), "");
    assert!(locker.lock_exclusive(CancellationToken::new(), args()).await.is_err());
}

#[test]
fn the_default_host_keeps_the_meta_prefix_and_the_port_of_a_node_that_has_not_started() {
    let host = DefaultRpcClientHost;
    assert_eq!(host.srv_port(), "9000");
    assert_eq!(host.meta_prefix(), s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::default());
}

#[test]
fn a_disconnected_peer_is_not_logged_and_other_failures_are() {
    let ctx = Ctx::background();
    peers_log_if(&ctx, Some(&grid::err_disconnected()), &[]);
    peers_log_if(&ctx, Some(&anyhow::anyhow!("peer exploded")), &["peers-test"]);
    peers_log_if(&ctx, None::<&anyhow::Error>, &[]);
    bug_log_if(&ctx, Some(&anyhow::anyhow!("internal inconsistency")), &["bug-test"]);
}

struct LockHost(Arc<grid::Manager>);

impl RpcClientHost for LockHost {
    fn lock_grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.0.clone())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_client_is_connected_when_the_lock_grid_knows_the_host_of_its_endpoint() {
    let grid = setup_test_grid(2).await.unwrap();
    let known = s3lite_types::cmd::new_endpoint(&format!("{}/data", grid.hosts[1])).unwrap();
    let unknown = s3lite_types::cmd::new_endpoint("http://nobody:9000/data").unwrap();
    assert!(newlock_rest_client(known.clone(), &DefaultRpcClientHost).connection.is_none(), "no lock grid yet");
    let host = LockHost(grid.managers[0].clone());
    assert!(newlock_rest_client(known, &host).connection.is_some());
    assert!(newlock_rest_client(unknown, &host).connection.is_none());
    grid.cleanup();
}
