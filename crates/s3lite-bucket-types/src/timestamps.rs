use chrono::TimeZone;
use s3lite_time::Timestamp;
use chrono::Utc;

// time.Time.IsZero(): year 1, Jan 1 00:00:00 UTC
pub fn timestamp_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

// zero time.Time{}
pub fn time_zero() -> Timestamp {
    Timestamp(Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).unwrap())
}
