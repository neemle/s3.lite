use super::*;
use crate::cmd::NoPeers;

#[tokio::test(start_paused = true)]
async fn cancelling_a_node_benchmark_releases_its_receive_wait() {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let receiver = &app.infra.net_perf_rx;
    receiver.open_connection();

    let ctx = Ctx::background().child();
    let cancel = async {
        // Cancel after the send window, while the inbound connection remains open.
        tokio::time::sleep(Duration::from_secs(3)).await;
        ctx.cancel();
    };
    let run = netperf(app, &ctx, Duration::from_secs(2));
    let (result, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(5), run), cancel);
    let active = receiver.active_connections();
    receiver.disconnect();

    let report = result.expect("cancellation releases the wait even before the inbound connection closes");
    assert_eq!(report.error, s3lite_ctx::CtxError::Canceled.to_string());
    assert_eq!((report.rx, report.tx), (0, 0));
    assert_eq!(active, 1);
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_node_benchmark_ends_the_measurement_window_early() {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let ctx = Ctx::background().child();
    let cancel = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        ctx.cancel();
    };
    let run = netperf(app, &ctx, Duration::from_secs(30));
    let (result, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(5), run), cancel);

    let report = result.expect("the benchmark ends before the rest of the measurement window");
    assert_eq!(report.error, s3lite_ctx::CtxError::Canceled.to_string());
    assert_eq!((report.rx, report.tx), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn shutting_down_ends_the_site_benchmark_measurement_window_early() {
    let app = Box::leak(Box::new(AppState::new()));
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("east".into())));
    let cluster = admin_types::SiteReplicationInfo {
        enabled: true,
        sites: vec![
            admin_types::PeerInfo { deployment_id: "east".into(), ..Default::default() },
            admin_types::PeerInfo { deployment_id: "west".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let ctx = Ctx::background().child();
    let cancel = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        ctx.cancel();
    };
    let run = site_netperf_with_cluster(app, &ctx, Duration::from_secs(30), &cluster);
    let (result, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(5), run), cancel);

    let report = result.expect("shutdown ends the site benchmark before the remaining measurement window");
    assert_eq!(report.error, s3lite_ctx::CtxError::Canceled.to_string());
    assert_eq!((report.rx, report.tx), (0, 0));
}
