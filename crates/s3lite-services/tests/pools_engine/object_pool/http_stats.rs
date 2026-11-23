//! The request and traffic statistics of the server, in total and per bucket.
use s3lite_iam::IamStoreSlots;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    BucketConfigUpdates, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, HTTPAPIStats, ResponseClass,
    new_bucket_conn_stats, new_bucket_http_stats, new_conn_stats, new_http_stats,
};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, RemoteTargetAdministration, ReplicationStatsReports,
    ReplicationStatsUpdates,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::http::ResponseStats;
use std::time::Duration;

fn response(status: u16) -> ResponseStats {
    ResponseStats::new(status, Duration::from_millis(3))
}

#[test]
fn a_response_is_classified_by_its_status_code() {
    let expected = [
        (0, ResponseClass::Unrecorded),
        (200, ResponseClass::Unrecorded),
        (304, ResponseClass::Unrecorded),
        (399, ResponseClass::Unrecorded),
        (400, ResponseClass::ClientError),
        (404, ResponseClass::ClientError),
        (498, ResponseClass::ClientError),
        (499, ResponseClass::Canceled),
        (500, ResponseClass::ServerError),
        (503, ResponseClass::ServerError),
    ];
    for (status, class) in expected {
        assert_eq!(ResponseClass::of_status(status), class, "status {status}");
    }
}

#[test]
fn the_counters_of_an_api_count_up_and_never_below_zero() {
    let counters = HTTPAPIStats::default();
    assert_eq!(counters.get_value("GetObject"), 0);
    counters.dec("GetObject");
    assert_eq!(counters.get_value("GetObject"), 0, "an unknown API stays absent");
    counters.inc("GetObject");
    counters.inc("GetObject");
    counters.inc("PutObject");
    counters.dec("GetObject");
    assert_eq!(counters.get_value("GetObject"), 1);
    counters.dec("PutObject");
    counters.dec("PutObject");
    assert_eq!(counters.get_value("PutObject"), 0, "never below zero");

    assert_eq!(counters.load(false).get("GetObject"), Some(&1));
    assert_eq!(counters.load(true).get("getobject"), Some(&1));
    assert!(counters.load(true).get("GetObject").is_none());
}

#[test]
fn the_server_statistics_count_requests_by_response_class() {
    let stats = new_http_stats();
    stats.update_stats("GetObject", &response(200));
    stats.update_stats("GetObject", &response(404));
    stats.update_stats("PutObject", &response(500));
    stats.update_stats("PutObject", &response(499));
    stats.update_stats("PutObject", &response(0));
    stats.add_requests_in_queue(3);
    stats.add_requests_in_queue(-1);
    stats.inc_s3_requests_incoming();
    stats.inc_s3_requests_incoming();
    stats.rejected_requests_auth.store(1, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_time.store(2, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_header.store(3, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_invalid.store(4, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(stats.load_requests_in_queue(), 2);

    let served = stats.to_server_http_stats(true);
    assert_eq!((served.s3_requests_incoming, served.s3_requests_in_queue), (2, 2));
    assert_eq!((served.total_s3_rejected_auth, served.total_s3_rejected_time, served.total_s3_rejected_header, served.total_s3_rejected_invalid), (1, 2, 3, 4));
    assert_eq!(served.total_s3_requests.api_stats.get("getobject"), Some(&2));
    assert_eq!(served.total_s3_requests.api_stats.get("putobject"), Some(&3));
    assert_eq!(served.total_s3_errors.api_stats.get("getobject"), Some(&1));
    assert_eq!(served.total_s3_errors.api_stats.get("putobject"), Some(&1));
    assert_eq!(served.total_s34xx_errors.api_stats.get("getobject"), Some(&1));
    assert_eq!(served.total_s35xx_errors.api_stats.get("putobject"), Some(&1));
    assert_eq!(served.total_s3_canceled.api_stats.get("putobject"), Some(&1));
    assert!(served.current_s3_requests.api_stats.is_empty());

    assert_eq!(stats.to_server_http_stats(false).s3_requests_incoming, 0, "the incoming counter restarts after it was read");
}

#[test]
fn the_traffic_of_the_server_is_counted_per_kind() {
    let traffic = new_conn_stats();
    traffic.inc_internode_input_bytes(1);
    traffic.inc_internode_output_bytes(20);
    traffic.inc_s3_input_bytes(300);
    traffic.inc_s3_output_bytes(4000);
    let served = traffic.to_server_conn_stats();
    assert_eq!((served.internode_input_bytes, served.internode_output_bytes, served.s3_input_bytes, served.s3_output_bytes), (1, 20, 300, 4000));
}

#[test]
fn the_requests_of_a_bucket_are_counted_while_they_run_and_when_they_end() {
    let stats = new_bucket_http_stats();
    assert_eq!(stats.load("photos").total_s3_requests.get_value("GetObject"), 0, "an unknown bucket has no counters");

    stats.update_http_stats("photos", "GetObject", None);
    stats.update_http_stats("photos", "GetObject", None);
    assert_eq!(stats.load("photos").current_s3_requests.get_value("GetObject"), 2);

    stats.update_http_stats("photos", "GetObject", Some(&response(200)));
    stats.update_http_stats("photos", "GetObject", Some(&response(404)));
    let counted = stats.load("photos");
    assert_eq!(counted.current_s3_requests.get_value("GetObject"), 0);
    assert_eq!(counted.total_s3_requests.get_value("GetObject"), 2);
    assert_eq!(counted.total_s34xx_errors.get_value("GetObject"), 1);

    stats.update_http_stats("photos", "PutObject", Some(&response(503)));
    stats.update_http_stats("photos", "PutObject", Some(&response(499)));
    stats.update_http_stats("photos", "PutObject", Some(&response(204)));
    let counted = stats.load("photos");
    assert_eq!((counted.total_s35xx_errors.get_value("PutObject"), counted.total_s3_canceled.get_value("PutObject"), counted.total_s3_requests.get_value("PutObject")), (1, 1, 3));

    stats.delete("photos");
    assert_eq!(stats.load("photos").total_s3_requests.get_value("GetObject"), 0, "a deleted bucket starts over");
    stats.delete("never-existed");
}

#[test]
fn the_traffic_of_a_bucket_is_reported_for_the_buckets_that_have_some() {
    let traffic = new_bucket_conn_stats();
    assert!(traffic.get_s3_in_out_bytes().is_none());
    assert!(traffic.get_bucket_s3_in_out_bytes(&["photos".to_string()]).is_none());

    traffic.inc_s3_input_bytes("photos", 10);
    traffic.inc_s3_input_bytes("photos", 5);
    traffic.inc_s3_output_bytes("photos", 7);
    traffic.inc_s3_output_bytes("docs", 1);

    let all = traffic.get_s3_in_out_bytes().unwrap();
    assert_eq!((all["photos"].in_, all["photos"].out, all["docs"].in_, all["docs"].out), (15, 7, 0, 1));

    assert!(traffic.get_bucket_s3_in_out_bytes(&[]).is_none(), "no bucket asked, nothing to report");
    let some = traffic.get_bucket_s3_in_out_bytes(&["photos".to_string(), "unknown".to_string()]).unwrap();
    assert_eq!(some.len(), 1);
    assert_eq!(some["photos"].in_, 15);

    traffic.delete("photos");
    assert_eq!(traffic.get_s3_in_out_bytes().unwrap().len(), 1);
    traffic.delete("photos");
}
