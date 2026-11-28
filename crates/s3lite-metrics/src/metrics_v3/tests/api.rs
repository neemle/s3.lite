use super::{
    load_buckets, load_plain,
    reported_when::{app, values},
};
use crate::MetricValues;
use crate::internal::http::ResponseStats;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn sample(metrics: &MetricValues, name: &str, labels: &[(&str, &str)]) -> Option<f64> {
    metrics
        .values
        .get(name)?
        .iter()
        .find(|sample| {
            labels
                .iter()
                .all(|(key, value)| sample.labels.get(*key).map(String::as_str) == Some(*value))
        })
        .map(|sample| sample.value)
}

#[test]
fn v3_node_requests_report_each_outcome_and_keep_the_transmit_direction() {
    let app = app();
    let tele = &app.tele;
    let http = &tele.http_stats;
    http.rejected_requests_auth.store(2, Ordering::SeqCst);
    http.rejected_requests_time.store(3, Ordering::SeqCst);
    http.rejected_requests_header.store(4, Ordering::SeqCst);
    http.rejected_requests_invalid.store(5, Ordering::SeqCst);
    http.add_requests_in_queue(6);
    http.inc_s3_requests_incoming();
    http.current_s3_requests.inc("GetObjectAttributes");
    for status in [200, 400, 502, 499] {
        http.update_stats(
            "GetObjectAttributes",
            &ResponseStats::new(status, Duration::from_millis(10)),
        );
    }
    tele.conn_stats.inc_s3_input_bytes(13);
    tele.conn_stats.inc_s3_output_bytes(29);

    let metrics = load_plain(app, "/api/requests");
    for (name, count) in [
        ("rejected_auth_total", 2.0),
        ("rejected_timestamp_total", 3.0),
        ("rejected_header_total", 4.0),
        ("rejected_invalid_total", 5.0),
        ("waiting_total", 6.0),
        ("incoming_total", 1.0),
        ("traffic_received_bytes", 13.0),
        ("traffic_sent_bytes", 29.0),
    ] {
        assert_eq!(sample(&metrics, name, &[("type", "s3")]), Some(count), "{name}");
    }
    for (name, count) in [
        ("inflight_total", 1.0),
        ("total", 4.0),
        ("errors_total", 2.0),
        ("4xx_errors_total", 1.0),
        ("5xx_errors_total", 1.0),
        ("canceled_total", 1.0),
    ] {
        assert_eq!(
            sample(&metrics, name, &[("type", "s3"), ("name", "GetObjectAttributes")]),
            Some(count),
            "{name}"
        );
    }
    assert_eq!(
        sample(
            &metrics,
            "ttfb_seconds_distribution",
            &[("type", "s3"), ("name", "GetObjectAttributes"), ("le", "+Inf")]
        ),
        Some(4.0)
    );
}

#[test]
fn v3_bucket_requests_are_scoped_to_the_requested_buckets_even_for_ttfb() {
    let app = app();
    let tele = &app.tele;
    for (bucket, received, sent) in [("uploads", 19, 0), ("downloads", 0, 41), ("out-of-scope", 5, 7)] {
        if received > 0 {
            tele.bucket_conn_stats.inc_s3_input_bytes(bucket, received);
        }
        if sent > 0 {
            tele.bucket_conn_stats.inc_s3_output_bytes(bucket, sent);
        }
    }
    for status in [201, 403, 504, 499] {
        tele.bucket_http_stats
            .update_http_stats("uploads", "UploadPartCopy", None);
        tele.bucket_http_stats.update_http_stats(
            "uploads",
            "UploadPartCopy",
            Some(&ResponseStats::new(status, Duration::from_millis(12))),
        );
    }
    tele.bucket_http_stats
        .update_http_stats("uploads", "UploadPartCopy", None);
    tele.bucket_http_stats
        .update_http_stats("out-of-scope", "UploadPartCopy", None);
    tele.bucket_http_stats.update_http_stats(
        "out-of-scope",
        "UploadPartCopy",
        Some(&ResponseStats::new(200, Duration::from_millis(12))),
    );

    let metrics = load_buckets(app, "/bucket/api", &["uploads".into(), "downloads".into()]);
    let uploads = [("bucket", "uploads"), ("type", "s3")];
    let downloads = [("bucket", "downloads"), ("type", "s3")];
    assert_eq!(sample(&metrics, "traffic_sent_bytes", &uploads), Some(19.0));
    assert_eq!(sample(&metrics, "traffic_received_bytes", &uploads), None);
    assert_eq!(sample(&metrics, "traffic_received_bytes", &downloads), Some(41.0));
    assert_eq!(sample(&metrics, "traffic_sent_bytes", &downloads), None);
    for (name, count) in [
        ("inflight_total", 1.0),
        ("total", 4.0),
        ("4xx_errors_total", 1.0),
        ("5xx_errors_total", 1.0),
        ("canceled_total", 1.0),
    ] {
        assert_eq!(
            sample(&metrics, name, &[uploads[0], uploads[1], ("name", "UploadPartCopy")]),
            Some(count),
            "{name}"
        );
    }
    assert_eq!(
        sample(
            &metrics,
            "ttfb_seconds_distribution",
            &[uploads[0], uploads[1], ("name", "UploadPartCopy"), ("le", "+Inf")]
        ),
        Some(4.0)
    );
    assert!(
        metrics
            .values
            .values()
            .flatten()
            .all(|sample| sample.labels["bucket"] != "out-of-scope")
    );
    assert_eq!(values(&metrics, "traffic_sent_bytes"), [19.0]);
}
