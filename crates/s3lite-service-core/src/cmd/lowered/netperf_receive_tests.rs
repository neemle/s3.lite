use super::*;
use crate::cmd::NoPeers;
use s3lite_time::Timestamp;

#[tokio::test(start_paused = true)]
async fn a_network_run_waits_for_the_last_inbound_connection_and_reports_the_measured_rate() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));
    let receiver = &app.infra.net_perf_rx;
    receiver.open_connection();
    let connected = Timestamp::from_secs_nanos(1_700_000_000, 0);
    *receiver.last_to_connect.lock() = connected;
    receiver.rx.store(12_000, Ordering::SeqCst);

    let close = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        receiver.disconnect();
        *receiver.first_to_disconnect.lock() = connected + Duration::from_secs(2);
    };
    let ctx = Ctx::background();
    let (report, ()) = tokio::join!(netperf(app, &ctx, Duration::from_secs(2)), close);
    assert_eq!(report.rx, 6_000);
    assert_eq!(report.tx, 0);
    assert!(report.error.is_empty());
    assert_eq!(receiver.active_connections(), 0);
    assert_eq!(receiver.sample(), (0.0, chrono::Duration::zero()));
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_network_sample_reports_a_disconnection_instead_of_throughput() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));
    let receiver = &app.infra.net_perf_rx;
    let earlier = Timestamp::from_secs_nanos(1_700_000_000, 0);
    receiver.open_connection();
    receiver.rx.store(1024, Ordering::SeqCst);
    receiver.disconnect();
    *receiver.first_to_disconnect.lock() = earlier;
    receiver.open_connection();
    *receiver.last_to_connect.lock() = earlier + Duration::from_secs(1);
    receiver.disconnect();

    let report = netperf(app, &Ctx::background(), Duration::from_secs(2)).await;
    assert_eq!(report.rx, 0);
    assert_eq!(report.error, "network disconnection issues detected");
}

#[tokio::test(start_paused = true)]
async fn stopping_a_site_run_signals_senders_and_returns_the_final_receive_sample() {
    let app = Box::leak(Box::new(AppState::new()));
    let receiver = &app.infra.site_net_perf_rx;
    receiver.open_connection();
    let connected = Timestamp::from_secs_nanos(1_700_000_000, 0);
    *receiver.last_to_connect.lock() = connected;
    receiver.rx.store(2048, Ordering::SeqCst);
    let reader = NetperfReader::random();
    let sender = tokio::spawn({
        let eof = reader.eof.clone();
        async move { eof.cancelled().await }
    });
    let close = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        receiver.disconnect();
        *receiver.first_to_disconnect.lock() = connected + Duration::from_secs(1);
    };
    let ctx = Ctx::background();
    let (result, ()) = tokio::join!(stop_site_run(&app.infra, &ctx, &reader, vec![sender]), close);
    assert_eq!(result, (2048.0, chrono::Duration::seconds(1)));
    assert!(reader.eof.is_cancelled());
    assert_eq!(receiver.sample(), (0.0, chrono::Duration::zero()));
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_site_benchmark_releases_its_receive_wait() {
    let app = Box::leak(Box::new(AppState::new()));
    let receiver = &app.infra.site_net_perf_rx;
    receiver.open_connection();
    let reader = NetperfReader::random();
    let ctx = Ctx::background().child();
    let cancel = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        ctx.cancel();
    };
    let stop = stop_site_run(&app.infra, &ctx, &reader, vec![]);
    let (stopped, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(5), stop), cancel);
    assert!(stopped.is_ok());
    assert!(reader.eof.is_cancelled());
}
