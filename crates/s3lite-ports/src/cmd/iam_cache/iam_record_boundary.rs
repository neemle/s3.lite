use s3lite_time::Timestamp;

/// Context value: records older than this boundary are revoked on apply.
#[derive(Clone)]
pub struct IamRecordBoundary(pub Timestamp);
