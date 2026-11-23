use crate::cmd::*;
use s3lite_time::Timestamp;

// The days from `now` to `until`, rounded up, for "object-lock-remaining-retention-days".
// Clearing retention (<Retention/>) has a zero RetainUntilDate, which must
// evaluate as 0 remaining days rather than a large positive math.Abs delta
// from year 0001.
pub(super) fn remaining_retention_days(until: Timestamp, now: Timestamp) -> i64 {
    if timestamp_is_zero(&until) || until <= now {
        return 0;
    }
    // Time.Sub saturates after about 292 years. Count whole nanoseconds in 128 bits instead so
    // maximum-retention policies also apply to distant RFC3339 dates; a started day counts as a day.
    const DAY_NANOS: i128 = 86_400 * 1_000_000_000;
    let seconds = i128::from(until.timestamp() - now.timestamp());
    let nanos = seconds * 1_000_000_000 + i128::from(until.timestamp_subsec_nanos()) - i128::from(now.timestamp_subsec_nanos());
    ((nanos + DAY_NANOS - 1) / DAY_NANOS) as i64
}
