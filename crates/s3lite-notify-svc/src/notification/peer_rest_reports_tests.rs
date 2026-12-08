use super::NotificationSys;
use crate::internal::rest;
use crate::pkg::net::parse_host;
use crate::{AppState, NoPeers, NotificationHandle, SpeedTestOpts, SpeedTestResult, admin_types};
use s3lite_ctx::Ctx;
use s3lite_rpc_client::{cmd::PeerRESTClient, gob};
use std::{io::Cursor, sync::Arc, time::Duration};

mod local_mrf;

const PEER: &str = "peer.example.invalid:9000";
const LOCAL: &str = "local.example.invalid:9000";

#[derive(Default)]
struct DiagnosticReplies {
    network_fails: bool,
    mrf_fails: bool,
    drive_available: bool,
}

#[async_trait::async_trait]
impl rest::RoundTripper for DiagnosticReplies {
    async fn round_trip(&self, request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        assert_eq!(request.method, "POST");
        let mut bytes = Vec::new();
        let path = request.url.path().rsplit('/').next().unwrap();
        match path {
            "netperf" if self.network_fails => anyhow::bail!("peer connection unavailable"),
            "getreplicationmrf" if self.mrf_fails => anyhow::bail!("peer could not read the replication backlog"),
            "getreplicationmrf" => {
                assert_eq!(
                    request.url.query_pairs().find(|(key, _)| key == "bucket").unwrap().1,
                    "photos"
                );
                let mut writer = gob::new_encoder(&mut bytes);
                writer.encode_value(&admin_types::ReplicationMRF {
                    node_name: PEER.into(),
                    bucket: "photos".into(),
                    object: "one.jpg".into(),
                    retry_count: 2,
                    ..Default::default()
                })?;
            }
            "netperf" => {
                assert_eq!(
                    request.url.query_pairs().find(|(key, _)| key == "duration").unwrap().1,
                    "1ms"
                );
                gob::new_encoder(&mut bytes).encode_value(&admin_types::NetperfNodeResult {
                    tx: 4_000,
                    rx: 2_000,
                    ..Default::default()
                })?;
            }
            "speedtest" => {
                assert_eq!(
                    request.url.query_pairs().find(|(key, _)| key == "bucket").unwrap().1,
                    "photos"
                );
                bytes.push(0);
                gob::new_encoder(&mut bytes).encode_value(&SpeedTestResult {
                    uploads: 1_024,
                    downloads: 2_048,
                    ..Default::default()
                })?;
            }
            "drivespeedtest" if self.drive_available => {
                bytes.push(0);
                gob::new_encoder(&mut bytes).encode_value(&admin_types::DriveSpeedTestResult {
                    endpoint: format!("http://{PEER}"),
                    drive_perf: vec![admin_types::DrivePerf {
                        path: "/data/drive1".into(),
                        read_throughput: 4096,
                        write_throughput: 2048,
                        ..Default::default()
                    }],
                    ..Default::default()
                })?;
            }
            "drivespeedtest" => {
                assert_eq!(
                    request.url.query_pairs().find(|(key, _)| key == "serial").unwrap().1,
                    "true"
                );
                bytes.push(1);
                bytes.extend_from_slice(b"drive busy");
            }
            _ => panic!("unexpected diagnostic request {path}"),
        }
        Ok(rest::HttpResponse {
            status: "200 OK".into(),
            status_code: 200,
            header: Default::default(),
            body: Box::new(rest::NopCloser(Cursor::new(bytes))),
        })
    }
}

fn test_system() -> NotificationSys {
    system_with_diagnostic_replies(DiagnosticReplies::default())
}

fn system_with_diagnostic_replies(replies: DiagnosticReplies) -> NotificationSys {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    *app.cells.rt.srv_addr.write() = LOCAL.into();
    let peer = Arc::new(PeerRESTClient {
        host: parse_host(PEER).unwrap(),
        rest_client: Arc::new(rest::new_client(
            &format!("http://{PEER}/s3lite/peer/v39").parse().unwrap(),
            Arc::new(replies),
            None,
        )),
        grid_host: format!("http://{PEER}"),
        grid_conn: Box::new(|| None),
    });
    NotificationSys::new(vec![peer.clone()], vec![Some(peer), None], app)
}

#[tokio::test]
async fn mrf_retries_are_streamed_only_for_the_selected_remote_node() {
    let sys = test_system();
    let handle: &dyn NotificationHandle = &sys;
    let mut stream = handle.get_replication_mrf(&Ctx::background(), "photos", PEER).await;
    let item = stream.recv().await.unwrap();
    assert_eq!(
        (
            item.node_name.as_str(),
            item.bucket.as_str(),
            item.object.as_str(),
            item.retry_count
        ),
        (PEER, "photos", "one.jpg", 2)
    );
    assert!(stream.recv().await.is_none());
    let mut other = handle
        .get_replication_mrf(&Ctx::background(), "photos", "excluded.example.invalid:9000")
        .await;
    assert!(other.recv().await.is_none());
}

#[tokio::test]
async fn peer_diagnostics_keep_the_remote_result_and_the_local_report() {
    let ctx = Ctx::background();
    let sys = test_system();
    let handle: &dyn NotificationHandle = &sys;
    let bandwidth = handle.netperf(&ctx, Duration::from_millis(1)).await;
    assert_eq!(bandwidth.len(), 2);
    assert_eq!((bandwidth[0].tx, bandwidth[0].rx), (4_000, 2_000));
    assert_eq!(bandwidth[0].endpoint, format!("http://{PEER}"));
    assert_eq!((bandwidth[1].tx, bandwidth[1].rx), (0, 0));

    let speed = handle
        .speed_test(
            &ctx,
            SpeedTestOpts {
                bucket_name: "photos".into(),
                ..Default::default()
            },
        )
        .await;
    assert_eq!(speed.len(), 2);
    assert_eq!((speed[0].uploads, speed[0].downloads), (1_024, 2_048));
    assert_eq!(speed[0].endpoint, format!("http://{PEER}"));
    assert_eq!(speed[1].error, crate::PeerError::ServerNotInitialized.to_string());

    let mut drives = handle
        .drive_speed_test(
            &ctx,
            admin_types::DriveSpeedTestOpts {
                serial: true,
                ..Default::default()
            },
        )
        .await;
    let first = drives.recv().await.unwrap();
    let second = drives.recv().await.unwrap();
    assert!(drives.recv().await.is_none());
    assert!(first.error == "drive busy" || second.error == "drive busy");
    assert_eq!(
        [&first, &second]
            .iter()
            .filter(|report| report.error.is_empty())
            .count(),
        1
    );
}

#[tokio::test]
async fn peer_network_failures_keep_the_address_and_drive_results_keep_throughput() {
    let system = system_with_diagnostic_replies(DiagnosticReplies {
        network_fails: true,
        drive_available: true,
        ..Default::default()
    });
    let ctx = Ctx::background();
    let hub: &dyn NotificationHandle = &system;
    let reports = hub.netperf(&ctx, Duration::from_millis(1)).await;
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].endpoint, format!("http://{PEER}"));
    assert!(reports[0].error.contains("peer connection unavailable"));
    assert!(reports[1].error.is_empty());

    let mut reports = hub.drive_speed_test(&ctx, admin_types::DriveSpeedTestOpts::default()).await;
    let first = reports.recv().await.unwrap();
    let second = reports.recv().await.unwrap();
    assert!(reports.recv().await.is_none());
    let peer = [&first, &second].into_iter().find(|report| report.endpoint == format!("http://{PEER}")).unwrap();
    assert!(peer.error.is_empty());
    assert_eq!(peer.drive_perf.len(), 1);
    let drive = &peer.drive_perf[0];
    assert_eq!((drive.path.as_str(), drive.read_throughput, drive.write_throughput), ("/data/drive1", 4096, 2048));
}

#[tokio::test]
async fn failure_to_open_the_requested_peers_backlog_ends_the_stream() {
    let sys = system_with_diagnostic_replies(DiagnosticReplies { mrf_fails: true, ..Default::default() });
    let hub: &dyn NotificationHandle = &sys;
    let mut report = hub.get_replication_mrf(&Ctx::background(), "photos", PEER).await;
    assert!(report.recv().await.is_none());
}
