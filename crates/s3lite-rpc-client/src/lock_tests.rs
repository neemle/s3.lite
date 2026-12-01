use crate::cmd::lock_rest_client::*;
use crate::internal::dsync;
use crate::rpc_test_support::{GridPair, PEER, TestHost, endpoint, ok};
use s3lite_rpc_proto::cmd::LockError;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_lock_port_uses_the_requested_grid_handler_and_preserves_its_verdict() {
    let grid = GridPair::connected().await;
    for (handler, code) in [
        (&*LOCK_RPC_LOCK, dsync::RESP_LOCK_CONFLICT),
        (&*LOCK_RPCR_LOCK, dsync::RESP_OK),
        (&*LOCK_RPCR_UNLOCK, dsync::RESP_LOCK_NOT_FOUND),
        (&*LOCK_RPC_REFRESH, dsync::RESP_LOCK_NOT_INITIALIZED),
        (&*LOCK_RPC_UNLOCK, 99),
        (&*LOCK_RPC_FORCE_UNLOCK, dsync::RESP_OK),
    ] {
        handler.register_handler(&grid.peer, Arc::new(move |args| {
            assert_eq!(args.resources, ["archive/report"]);
            ok(dsync::LockResp { code, err: "lock backend error".into(), ..Default::default() })
        }), &[]).unwrap();
    }
    let client = newlock_rest_client(endpoint(), &TestHost { grid: grid.client.clone(), transport: None });
    let locker: &dyn dsync::NetLocker = &client;
    assert!(locker.is_online());
    assert!(!locker.is_local());
    assert_eq!(locker.string(), PEER);
    verify_verdicts(locker).await;
    locker.close().unwrap();
}

async fn verify_verdicts(locker: &dyn dsync::NetLocker) {
    let args = || dsync::LockArgs { resources: vec!["archive/report".into()], ..Default::default() };
    let ctx = CancellationToken::new();
    assert!(!locker.lock_exclusive(ctx.clone(), args()).await.unwrap());
    assert!(locker.r_lock(ctx.clone(), args()).await.unwrap());
    assert!(!locker.r_unlock(ctx.clone(), args()).await.unwrap());
    let error = locker.refresh(ctx.clone(), args()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &LockError::NotInitialized));
    let error = locker.unlock_exclusive(ctx.clone(), args()).await.unwrap_err();
    assert_eq!(error.to_string(), "lock backend error");
    assert!(locker.force_unlock(ctx, args()).await.unwrap());
}
