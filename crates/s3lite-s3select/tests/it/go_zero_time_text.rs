//! Go-layout formatting of an unset time (was the tail of `unset_time_reads_like_go_zero_time` in tests/golden_manual.rs;
//! it moved with the Go layout engine that does the formatting).
use chrono::TimeZone;
use s3lite_s3select::vendor::time::GoTime;
use s3lite_time::Timestamp;

#[test]
fn unset_time_formats_like_go_zero_time() {
    assert_eq!(Timestamp::default().format("2006-01-02T15:04:05Z07:00"), "0001-01-01T00:00:00Z");
    assert_eq!(Timestamp::epoch().format("2006-01-02T15:04:05Z07:00"), "1970-01-01T00:00:00Z");
    assert_eq!(Timestamp::from(chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()).format("2006-01-02T15:04:05Z07:00"), "2023-11-14T22:13:20Z");
}
