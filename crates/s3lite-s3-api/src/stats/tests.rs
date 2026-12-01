use super::*;
use s3lite_services::cmd::AppState;
use s3lite_time::Timestamp;
use std::time::Duration;

/// The statistics of a request live in the process state of the server; a test counts them in a state of its own.
fn state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn ended(status: u16) -> Ended {
    Ended { started: Timestamp::now(), status, ttfb: Duration::from_millis(5), header_bytes: 128, in_bytes: 7, out_bytes: 4096 }
}

#[test]
fn a_request_of_a_known_bucket_counts_in_flight_and_then_in_the_totals_of_that_bucket() {
    let state = state();
    begin(state, "GetObject", "photos");
    assert_eq!(state.tele.http_stats.current_s3_requests.get_value("GetObject"), 1);
    assert_eq!(state.tele.bucket_http_stats.load("photos").current_s3_requests.get_value("GetObject"), 1);

    finish(state, "GetObject", "photos", &ended(200));
    let bucket = state.tele.bucket_http_stats.load("photos");
    assert_eq!(bucket.current_s3_requests.get_value("GetObject"), 0, "the request is no longer in flight");
    assert_eq!(bucket.total_s3_requests.get_value("GetObject"), 1);
    assert_eq!(bucket.total_s34xx_errors.get_value("GetObject"), 0);
    assert_eq!(state.tele.http_stats.current_s3_requests.get_value("GetObject"), 0);
    assert_eq!(state.tele.http_stats.total_s3_requests.get_value("GetObject"), 1);
}

#[test]
fn a_refused_request_counts_an_error_and_a_request_without_a_bucket_counts_no_bucket() {
    let state = state();
    begin(state, "PutObject", "");
    assert_eq!(state.tele.bucket_http_stats.load("photos").current_s3_requests.get_value("PutObject"), 0, "no bucket means no per-bucket counter");

    finish(state, "PutObject", "", &ended(403));
    assert_eq!(state.tele.http_stats.total_s3_requests.get_value("PutObject"), 1);
    assert_eq!(state.tele.http_stats.total_s34xx_errors.get_value("PutObject"), 1);
    assert_eq!(state.tele.bucket_http_stats.load("photos").total_s3_requests.get_value("PutObject"), 0);
}