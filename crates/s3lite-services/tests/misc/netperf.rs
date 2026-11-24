//! The network performance tests of a node that has no peer and no site replication: what they report of what they received,
//! a sender that is still connected when the run ends, and the failures they note.
use s3lite_admin_types::PeerInfo;
use s3lite_ctx::Ctx;
use s3lite_kernel::internal::ioutil::IoCloser;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_netperf_without_peers_waits_for_a_sender_that_is_connected_and_notes_a_receiver_that_saw_no_end() {
    let server = TestServer::start("netperf").await;
    let app = server.app;

    // a sender is still connected when the run ends: the run waits for it to go
    app.infra.net_perf_rx.open_connection();
    let leaving = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        app.infra.net_perf_rx.disconnect();
    });
    let result = netperf(app, &Ctx::background(), Duration::from_millis(50)).await;
    leaving.await.unwrap();
    assert!(result.error.is_empty(), "{}", result.error);

    // the first peer disconnected before the last one connected: the receiver saw no end
    app.infra.net_perf_rx.open_connection();
    app.infra.net_perf_rx.active_connections.store(0, Ordering::SeqCst);
    let result = netperf(app, &Ctx::background(), Duration::from_millis(20)).await;
    assert_eq!(result.error, "network disconnection issues detected");
    assert_eq!(result.rx, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_netperf_between_sites_needs_a_site_replication_and_notes_a_site_it_cannot_reach() {
    let server = TestServer::start("netperf-site").await;
    let app = server.app;
    // a site replication that lists no site is measured as one site, and one that cannot say who its sites are has nothing to measure
    let result = site_netperf(app, &Ctx::background(), Duration::from_millis(10)).await;
    assert!(result.total_conn > 0, "{result:?}");
    app.repl.site_replication_sys.svc_set(Some(std::sync::Arc::new(DisabledSiteReplication)));
    let result = site_netperf(app, &Ctx::background(), Duration::from_millis(10)).await;
    assert!(result.error.contains("not configured"), "{}", result.error);

    let reader = NetperfReader::random();
    let errors = parking_lot::Mutex::new(String::new());
    let site = PeerInfo { name: "far".into(), deployment_id: "far-id".into(), ..Default::default() };
    perf_dev_null(&app.repl, &Ctx::background(), &site, reader.clone(), &errors).await;
    assert!(errors.lock().starts_with("error with far: "), "{}", errors.lock());
    // a test that is over before the call is made: whichever of the two ready answers is taken, nothing is left running
    let over = Ctx::background().child();
    over.cancel();
    for _ in 0..20 {
        perf_dev_null(&app.repl, &over, &site, reader.clone(), &errors).await;
    }

    assert!(NetperfArcReader(reader).close().is_ok());
}
