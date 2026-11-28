use crate::{
    BucketHTTPAPIStats, ResponseClass, api_stats_to_i64, new_bucket_conn_stats, new_bucket_http_stats, new_conn_stats,
    new_http_stats,
};
use std::collections::HashMap;
use std::time::Duration;

#[test]
fn request_and_connection_statistics_snapshot_and_reset_as_documented() {
    let stats = new_http_stats();
    assert_eq!(stats.load_requests_in_queue(), 0);
    stats.add_requests_in_queue(3);
    stats.inc_s3_requests_incoming();
    stats.inc_s3_requests_incoming();
    stats.current_s3_requests.inc("GetObject");
    stats.total_s3_requests.inc("GetObject");
    stats.total_s34xx_errors.inc("GetObject");
    stats
        .rejected_requests_auth
        .store(2, std::sync::atomic::Ordering::SeqCst);

    let snapshot = stats.to_server_http_stats(true);
    assert_eq!(snapshot.s3_requests_incoming, 2);
    assert_eq!(snapshot.s3_requests_in_queue, 3);
    assert_eq!(snapshot.total_s3_rejected_auth, 2);
    assert_eq!(snapshot.current_s3_requests.api_stats.get("getobject"), Some(&1));
    assert_eq!(snapshot.total_s34xx_errors.api_stats.get("getobject"), Some(&1));
    assert_eq!(stats.to_server_http_stats(false).s3_requests_incoming, 0);

    let conn = new_conn_stats();
    conn.inc_internode_input_bytes(11);
    conn.inc_internode_output_bytes(12);
    conn.inc_s3_input_bytes(13);
    conn.inc_s3_output_bytes(14);
    let conn = conn.to_server_conn_stats();
    assert_eq!(
        (
            conn.internode_input_bytes,
            conn.internode_output_bytes,
            conn.s3_input_bytes,
            conn.s3_output_bytes
        ),
        (11, 12, 13, 14)
    );
}

#[test]
fn bucket_counters_track_lifecycle_status_and_response_classes() {
    assert_eq!(ResponseClass::of_status(0), ResponseClass::Unrecorded);
    assert_eq!(ResponseClass::of_status(499), ResponseClass::Canceled);
    assert_eq!(ResponseClass::of_status(400), ResponseClass::ClientError);
    assert_eq!(ResponseClass::of_status(500), ResponseClass::ServerError);
    assert_eq!(ResponseClass::of_status(200), ResponseClass::Unrecorded);

    let bucket_stats = new_bucket_http_stats();
    assert_eq!(bucket_stats.load("b").current_s3_requests.get_value("GetObject"), 0);
    bucket_stats.update_http_stats("b", "GetObject", None);
    let in_flight = bucket_stats.load("b");
    assert_eq!(in_flight.current_s3_requests.get_value("GetObject"), 1);
    bucket_stats.update_http_stats(
        "b",
        "GetObject",
        Some(&s3lite_http::internal::http::ResponseStats::new(
            499,
            Duration::from_millis(1),
        )),
    );
    let completed = bucket_stats.load("b");
    assert_eq!(completed.current_s3_requests.get_value("GetObject"), 0);
    assert_eq!(completed.total_s3_requests.get_value("GetObject"), 1);
    assert_eq!(completed.total_s3_canceled.get_value("GetObject"), 1);
    bucket_stats.update_http_stats(
        "b",
        "GetObject",
        Some(&s3lite_http::internal::http::ResponseStats::new(403, Duration::ZERO)),
    );
    bucket_stats.update_http_stats(
        "b",
        "GetObject",
        Some(&s3lite_http::internal::http::ResponseStats::new(503, Duration::ZERO)),
    );
    let completed = bucket_stats.load("b");
    assert_eq!(completed.total_s34xx_errors.get_value("GetObject"), 1);
    assert_eq!(completed.total_s35xx_errors.get_value("GetObject"), 1);
    bucket_stats.delete("b");
    assert_eq!(bucket_stats.load("b").total_s3_requests.get_value("GetObject"), 0);

    let api = BucketHTTPAPIStats::default();
    api.count_response("x", ResponseClass::Unrecorded);
    assert_eq!(api.total_s34xx_errors.get_value("x"), 0);
    assert_eq!(api.total_s35xx_errors.get_value("x"), 0);
}

#[test]
fn finished_http_requests_count_client_server_and_cancelled_errors() {
    let stats = new_http_stats();
    for status in [200, 499, 403, 503] {
        stats.update_stats(
            "GetObject",
            &s3lite_http::internal::http::ResponseStats::new(status, Duration::from_millis(2)),
        );
    }
    let snapshot = stats.to_server_http_stats(false);
    assert_eq!(snapshot.total_s3_requests.api_stats.get("GetObject"), Some(&4));
    assert_eq!(snapshot.total_s3_errors.api_stats.get("GetObject"), Some(&2));
    assert_eq!(snapshot.total_s34xx_errors.api_stats.get("GetObject"), Some(&1));
    assert_eq!(snapshot.total_s35xx_errors.api_stats.get("GetObject"), Some(&1));
    assert_eq!(snapshot.total_s3_canceled.api_stats.get("GetObject"), Some(&1));
}

#[test]
fn bucket_byte_snapshots_distinguish_empty_and_selected_buckets() {
    let stats = new_bucket_conn_stats();
    assert!(stats.get_s3_in_out_bytes().is_none());
    assert!(stats.get_bucket_s3_in_out_bytes(&["b".into()]).is_none());
    stats.inc_s3_input_bytes("b", 7);
    stats.inc_s3_output_bytes("b", 9);
    stats.inc_s3_input_bytes("other", 20);
    let all = stats.get_s3_in_out_bytes().unwrap();
    assert_eq!((all["b"].in_, all["b"].out), (7, 9));
    let selected = stats
        .get_bucket_s3_in_out_bytes(&["b".into(), "missing".into()])
        .unwrap();
    assert_eq!(selected.len(), 1);
    stats.delete("b");
    assert!(stats.get_bucket_s3_in_out_bytes(&[]).is_none());
}

#[test]
fn counter_helpers_preserve_case_options_and_widen_values() {
    let api = crate::HTTPAPIStats::default();
    api.dec("missing");
    api.inc("GetObject");
    api.dec("GetObject");
    api.dec("GetObject");
    assert_eq!(api.get_value("GetObject"), 0);
    api.inc("GetObject");
    assert!(api.load(false).contains_key("GetObject"));
    assert!(api.load(true).contains_key("getobject"));
    assert_eq!(
        api_stats_to_i64(HashMap::from([("GetObject".into(), 4isize)]))["GetObject"],
        4
    );
}
