//! `ResponseStats`: what the HTTP statistics read of an answered request.
use s3lite_http::internal::http as xhttp;
use std::time::Duration;

#[test]
fn an_answer_reports_its_status_and_time_to_first_byte() {
    let stats = xhttp::ResponseStats::new(206, Duration::from_millis(3));
    assert_eq!(stats.status_code(), 206);
    assert_eq!(stats.ttfb(), Duration::from_millis(3));
}
