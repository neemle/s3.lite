use s3lite_time::Timestamp;
use chrono::{Days, NaiveDate, NaiveTime};
use crate::internal::bucket::lifecycle::lifecycle::lifecycle_event::event_order;
use crate::internal::bucket::lifecycle::lifecycle::NONE_ACTION;
use crate::internal::bucket::lifecycle::lifecycle::Event;

/// The event to act on first, or the no-op event when there is none.
pub(super) fn earliest_event(mut events: Vec<Event>, now: Timestamp) -> Event {
    if events.is_empty() {
        return Event { action: NONE_ACTION, ..Default::default() };
    }
    // slices.SortFunc (the reference uses insertion sort for n <= 12, replicated here since the
    // comparator is not a strict total order and Rust's sort_by may panic on that)
    for i in 1..events.len() {
        let mut j = i;
        while j > 0 && event_order(now, &events[j], &events[j - 1]) < 0 {
            events.swap(j, j - 1);
            j -= 1;
        }
    }
    events.remove(0)
}

// ExpectedExpiryTime calculates the expiry, transition or restore date/time based on a object modtime.
/// The expected transition or restore time is always a midnight time following the object
/// modification time plus the number of transition/restore days.
///
///	e.g. If the object modtime is `Thu May 21 13:42:50 GMT 2020` and the object should
///	    transition in 1 day, then the expected transition time is `Fri, 23 May 2020 00:00:00 GMT`
pub fn expected_expiry_time(mod_time: Timestamp, days: isize) -> Timestamp {
    if days == 0 {
        return mod_time;
    }
    let offset = days.saturating_add(1);
    let current_date = mod_time.date_naive();
    let delta = Days::new(offset.unsigned_abs() as u64);
    let expiry_date = if offset >= 0 {
        current_date.checked_add_days(delta).unwrap_or(NaiveDate::MAX)
    } else {
        current_date.checked_sub_days(delta).unwrap_or(NaiveDate::MIN)
    };
    Timestamp(expiry_date.and_time(NaiveTime::MIN).and_utc())
}

// w.Set(k, v) on the response header map; a value `http` rejects is not set.
pub(super) fn set_header(w: &mut http::HeaderMap, key: &str, text: &str) {
    if let (Ok(key), Ok(text)) = (http::HeaderName::from_bytes(key.as_bytes()), http::HeaderValue::from_str(text)) {
        w.insert(key, text);
    }
}

#[cfg(test)]
#[path = "expiry_overflow_tests.rs"]
mod expiry_overflow_tests;
