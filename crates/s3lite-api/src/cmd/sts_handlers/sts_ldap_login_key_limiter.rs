use s3lite_time::Timestamp;

#[derive(Debug, Clone)]
pub(crate) struct StsLDAPLoginKeyLimiter {
    pub tokens: f64,
    pub last_refill: Timestamp,
    pub last_seen: Timestamp,
    pub in_flight: i32,
}
