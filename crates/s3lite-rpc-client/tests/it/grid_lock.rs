//! `lockRESTClient` over the grid: the answer codes of the lock server and the connection states.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, LockResp, NetLocker};
use s3lite_grid::internal::grid::{self, SetupTestGrid, TestGrid};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::LockError;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

async fn pair() -> (TestGrid, lockRESTClient) {
    env();
    let g = SetupTestGrid(2).await.unwrap();
    let conn = g.Managers[0].Connection(&g.Hosts[1]);
    conn.as_ref().unwrap().WaitForConnect(Ctx::background()).await.unwrap();
    (g, lockRESTClient { connection: conn })
}

fn args() -> LockArgs {
    LockArgs {
        UID: "uid-1".into(),
        Resources: vec!["bucket/obj".into()],
        Owner: "node-a".into(),
        Source: "test".into(),
        Quorum: Some(2),
    }
}

fn answer(code: u8, text: &str) -> Arc<dyn Fn(&mut LockArgs) -> (LockResp, Option<grid::RemoteErr>) + Send + Sync> {
    let text = text.to_string();
    Arc::new(move |_| {
        (
            LockResp {
                Code: code,
                Err: text.clone(),
            },
            None,
        )
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_arguments_reach_the_server_unchanged_and_ok_means_granted() {
    let (g, c) = pair().await;
    let got = Arc::new(Mutex::new(Vec::<LockArgs>::new()));
    let seen = got.clone();
    lockRPCLock
        .Register(
            &g.Managers[1],
            Arc::new(move |a: &mut LockArgs| {
                seen.lock().unwrap().push(a.clone());
                (
                    LockResp {
                        Code: s3lite_dsync::RespOK,
                        Err: String::new(),
                    },
                    None,
                )
            }),
            &[],
        )
        .unwrap();

    let granted = c.Lock(CancellationToken::new(), args()).await.unwrap();

    assert!(granted);
    let seen = got.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let a = &seen[0];
    assert_eq!(
        (a.UID.as_str(), a.Owner.as_str(), a.Source.as_str(), a.Quorum),
        ("uid-1", "node-a", "test", Some(2))
    );
    assert_eq!(a.Resources, vec!["bucket/obj".to_string()]);
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conflict_and_not_found_are_a_plain_false_not_an_error() {
    let (g, c) = pair().await;
    lockRPCRLock
        .Register(&g.Managers[1], answer(s3lite_dsync::RespLockConflict, ""), &[])
        .unwrap();
    lockRPCRUnlock
        .Register(&g.Managers[1], answer(s3lite_dsync::RespLockNotFound, ""), &[])
        .unwrap();

    assert!(
        !c.RLock(CancellationToken::new(), args()).await.unwrap(),
        "someone else holds it"
    );
    assert!(
        !c.RUnlock(CancellationToken::new(), args()).await.unwrap(),
        "the lock is already gone"
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lock_server_that_has_not_started_is_the_typed_not_initialized_error() {
    let (g, c) = pair().await;
    lockRPCRefresh
        .Register(&g.Managers[1], answer(s3lite_dsync::RespLockNotInitialized, ""), &[])
        .unwrap();

    let err = c.Refresh(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(
        s3lite_errkit::find::<_, LockError>(&err),
        Some(&LockError::NotInitialized),
        "{err:?}"
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_other_code_carries_the_server_text_as_the_error() {
    let (g, c) = pair().await;
    lockRPCUnlock
        .Register(&g.Managers[1], answer(s3lite_dsync::RespErr, "disk exploded"), &[])
        .unwrap();

    let err = c.Unlock(CancellationToken::new(), args()).await.unwrap_err();

    assert_eq!(err.to_string(), "disk exploded");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_without_the_handler_fails_the_call() {
    let (g, c) = pair().await;

    let err = c.ForceUnlock(CancellationToken::new(), args()).await.unwrap_err();

    assert!(err.to_string().contains("Invalid Handler for type"), "{err}");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_net_locker_view_delegates_and_reports_the_remote_and_its_state() {
    let (g, c) = pair().await;
    lockRPCLock
        .Register(&g.Managers[1], answer(s3lite_dsync::RespOK, ""), &[])
        .unwrap();
    let locker: Arc<dyn NetLocker> = Arc::new(c);

    assert!(locker.Lock(CancellationToken::new(), args()).await.unwrap());
    assert!(locker.IsOnline());
    assert!(!locker.IsLocal());
    assert_eq!(locker.String(), g.Hosts[1]);
    assert!(locker.Close().is_ok());

    g.Managers[1].debugMsg(grid::debugShutdown, &[]);
    eventually("the lock grid link to drop", 20, || !locker.IsOnline()).await;
    g.Cleanup();
}
