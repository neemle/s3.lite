use crate::timestamps::time_zero;
use s3lite_types::cmd::ObjectInfo;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};

// PoolObjInfo represents the state of current object version per pool
#[derive(Clone)]
pub struct PoolObjInfo {
    pub index: usize,
    pub obj_info: ObjectInfo,
    pub err: Option<s3lite_errkit::Shared>,
}

impl Default for PoolObjInfo {
    fn default() -> Self {
        PoolObjInfo { index: 0, obj_info: ObjectInfo::default(), err: None }
    }
}

// lockRevisionTime parses the timestamp of an Object Lock revision. Unlike
// olderThan, a missing, malformed or zero timestamp orders nothing.
pub fn lock_revision_time(stamp: &str) -> (Timestamp, bool) {
    match DateTime::parse_from_rfc3339(stamp) {
        Ok(parsed) => {
            let revision_time = Timestamp(parsed.with_timezone(&Utc));
            let valid = !revision_time.is_zero();
            (revision_time, valid)
        }
        Err(_) => (time_zero(), false),
    }
}
