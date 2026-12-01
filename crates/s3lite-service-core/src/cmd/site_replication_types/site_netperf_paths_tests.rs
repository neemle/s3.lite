use super::site_topology_tests::SiteTopology;
use crate::admin_types;
use crate::cmd::{AppState, NetperfReader, SiteSenders, site_netperf};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn topology() -> (&'static AppState, Vec<admin_types::PeerInfo>) {
    let app = Box::leak(Box::new(AppState::new()));
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("east".into())));
    let sites: Vec<_> = ["east", "west"]
        .into_iter()
        .map(|name| admin_types::PeerInfo {
            name: name.into(),
            deployment_id: name.into(),
            endpoint: format!("https://{name}.example.test:9000"),
            ..Default::default()
        })
        .collect();
    *app.repl.site_replication_sys.write() = Some(Arc::new(SiteTopology {
        deployment_id: "east".into(),
        info: admin_types::SiteReplicationInfo {
            enabled: true,
            name: "east".into(),
            sites: sites.clone(),
            ..Default::default()
        },
    }));
    (app, sites)
}

#[tokio::test(start_paused = true)]
async fn site_benchmark_fans_out_to_remote_sites_and_keeps_the_peer_failure() {
    let (app, sites) = topology();
    let errors = Arc::new(parking_lot::Mutex::new(String::new()));
    let workers = SiteSenders {
        app,
        host: app.host_ports(),
        ctx: Ctx::background(),
        duration: Duration::from_secs(2),
        reader: NetperfReader::random(),
        errors: errors.clone(),
    }
    .spawn(&sites, 2);
    assert_eq!(workers.len(), 2);
    for task in workers {
        task.await.unwrap();
    }
    assert_eq!(
        *errors.lock(),
        "error with west: site replication client unavailable for west"
    );
}

#[tokio::test(start_paused = true)]
async fn site_benchmark_preserves_a_valid_receive_sample_and_flags_a_missing_one() {
    let (app, _) = topology();
    let receiver = &app.infra.site_net_perf_rx;
    let time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    receiver.open_connection();
    receiver.rx.store(512, Ordering::SeqCst);
    receiver.disconnect();
    *receiver.last_to_connect.lock() = time;
    *receiver.first_to_disconnect.lock() = time + Duration::from_secs(1);
    let ctx = Ctx::background();
    let result = site_netperf(app, &ctx, Duration::from_secs(2)).await;
    assert_eq!((result.rx, result.rx_total_duration), (512, Duration::from_secs(1)));
    assert_eq!(result.tx_total_duration, Duration::from_secs(2));
    assert_eq!(result.total_conn, 18);
    assert!(result.error.starts_with("error with west:"));

    let missing = site_netperf(app, &ctx, Duration::from_secs(2)).await;
    assert_eq!((missing.rx, missing.rx_total_duration), (0, Duration::ZERO));
    assert_eq!(
        missing.error,
        "detected network disconnections, possibly an unstable network"
    );
}
