use s3lite_time::Timestamp;
use std::sync::LazyLock;

// Beginning of unix time is treated as sentinel value here.
pub static TIME_SENTINEL: LazyLock<Timestamp> = LazyLock::new(Timestamp::epoch);
