use super::*;

#[tokio::test]
async fn offline_pool_status_reports_zero_available_capacity() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background();
    for invalid in [-1, 2] {
        let error = admin.status(&ctx, invalid).await.unwrap_err();
        assert!(matches!(
            error.downcast_ref::<RequestError>(),
            Some(RequestError::InvalidArgument)
        ));
    }
    let first = admin.status(&ctx, 0).await.unwrap();
    let decommission = first.decommission.unwrap();
    assert_eq!((decommission.total_size, decommission.current_size), (0, 0));
    assert!(pools.pool_meta.read().pools[0].decommission.is_none());

    pools.pool_meta.write().pools[1].decommission = Some(PoolDecommissionInfo {
        start_time: Timestamp::now(),
        total_size: 100,
        current_size: 50,
        ..Default::default()
    });
    let second = admin.status(&ctx, 1).await.unwrap().decommission.unwrap();
    assert_eq!((second.total_size, second.current_size), (0, 0));
    assert!(!second.start_time.is_zero());
}

#[tokio::test]
async fn stopping_a_rebalance_without_a_worker_is_idempotent() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background();
    assert!(!admin.is_rebalance_started(&ctx).await);
    admin.start_rebalance();
    admin.stop_rebalance().unwrap();
    assert!(pools.rebal_cancel.lock().is_none());

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        stopped_at: Timestamp::now(),
        ..Default::default()
    });
    assert!(!admin.is_rebalance_started(&ctx).await);
    admin.start_rebalance();
    admin.stop_rebalance().unwrap();
    assert!(pools.rebal_cancel.lock().is_none());
}

#[tokio::test]
async fn stopping_an_active_rebalance_cancels_the_saved_context() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background().child();
    let mut participating = RebalanceStats {
        participating: true,
        ..Default::default()
    };
    participating.info.status = REBAL_STARTED;
    *pools.rebal_meta.write() = Some(RebalanceMeta {
        pool_stats: vec![Some(participating), Some(RebalanceStats::default())],
        ..Default::default()
    });
    *pools.rebal_cancel.lock() = Some(ctx.clone());
    assert!(admin.is_rebalance_started(&ctx).await);
    admin.stop_rebalance().unwrap();
    assert!(ctx.is_cancelled());
    assert!(pools.rebal_cancel.lock().is_none());
}
