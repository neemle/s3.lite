//! The drive report of a node counted into the online and the offline disks of the backend info: the state of a drive
//! decides which counter it joins, and a drive of the root filesystem is moved to the offline count.

use super::*;
use crate::admin_types;

/// One drive of the report: its endpoint, the state the scanner of the drive last saw, and whether it is the disk of the
/// root filesystem.
fn disk(endpoint: &str, state: &str, root_disk: bool) -> admin_types::Disk {
    admin_types::Disk { endpoint: endpoint.to_string(), state: state.to_string(), root_disk, ..Default::default() }
}

/// The counters sorted by endpoint, so the report of a node can be read as it is written.
fn counts(disks: &admin_types::BackendDisks) -> Vec<(String, i32)> {
    let mut entries: Vec<(String, i32)> = disks.iter().map(|(endpoint, count)| (endpoint.clone(), *count)).collect();
    entries.sort();
    entries
}

#[test]
fn a_drive_that_is_ok_or_only_unformatted_is_counted_online() {
    let report = [disk("/drive1", admin_types::DRIVE_STATE_OK, false), disk("/drive2", admin_types::DRIVE_STATE_UNFORMATTED, false), disk("/drive1", admin_types::DRIVE_STATE_OK, false)];
    let (online, offline) = get_online_offline_disks_stats(&report);
    assert_eq!(counts(&online), [("/drive1".to_string(), 2), ("/drive2".to_string(), 1)], "an unformatted drive is usable, and every drive of an endpoint is counted for it");
    assert_eq!(counts(&offline), [("/drive1".to_string(), 0), ("/drive2".to_string(), 0)], "the endpoint of a usable drive is named with no offline drive");
}

#[test]
fn a_drive_that_is_not_usable_is_counted_offline() {
    let report = [disk("/drive1", admin_types::DRIVE_STATE_FAULTY, false), disk("/drive2", admin_types::DRIVE_STATE_MISSING, false), disk("/drive1", admin_types::DRIVE_STATE_OK, false)];
    let (online, offline) = get_online_offline_disks_stats(&report);
    assert_eq!(counts(&online), [("/drive1".to_string(), 1), ("/drive2".to_string(), 0)]);
    assert_eq!(counts(&offline), [("/drive1".to_string(), 1), ("/drive2".to_string(), 1)], "a faulty and a missing drive are offline, each for its own endpoint");
}

#[test]
fn a_drive_of_the_root_filesystem_moves_from_the_online_to_the_offline_count() {
    let report = [disk("/drive1", admin_types::DRIVE_STATE_OK, true), disk("/drive2", admin_types::DRIVE_STATE_OK, false)];
    let (online, offline) = get_online_offline_disks_stats(&report);
    assert_eq!(counts(&online), [("/drive1".to_string(), 0), ("/drive2".to_string(), 1)], "the drive of the root filesystem is not a usable drive of the backend");
    assert_eq!(counts(&offline), [("/drive1".to_string(), 1), ("/drive2".to_string(), 0)], "it is counted offline so a single-drive setup still reports its drives");
}

#[test]
fn a_report_whose_offline_count_already_holds_every_drive_is_left_as_it_is() {
    let report = [disk("/drive1", admin_types::DRIVE_STATE_OFFLINE, false), disk("/drive2", admin_types::DRIVE_STATE_CORRUPT, false)];
    let (online, offline) = get_online_offline_disks_stats(&report);
    assert_eq!(counts(&online), [("/drive1".to_string(), 0), ("/drive2".to_string(), 0)]);
    assert_eq!(counts(&offline), [("/drive1".to_string(), 1), ("/drive2".to_string(), 1)], "the two drives of the report are the two drives counted offline, so no drive is reclassified");
}

#[tokio::test]
async fn the_liveness_probe_reports_an_invalid_peer_address_before_sending_a_request() {
    use crate::cmd::{AppState, Endpoint};
    use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
    use std::{sync::Arc, time::Duration};

    struct NoRequest;

    #[async_trait::async_trait]
    impl RoundTripper for NoRequest {
        async fn round_trip_streaming(&self, _: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
            panic!("the malformed peer address must fail before transport is used");
        }
    }

    let app = AppState::new();
    app.infra.internode_transport.svc_set(Some(Arc::new(NoRequest)));
    let endpoint = Endpoint {
        url: s3lite_urlkit::URL { scheme: "https".into(), host: "[2001:db8::1".into(), ..Default::default() },
        ..Default::default()
    };

    let error = is_server_resolvable(&app.infra, &endpoint, Duration::from_secs(1)).await.unwrap_err();
    assert!(error.downcast_ref::<http::Error>().is_some(), "{error:#}");
}
