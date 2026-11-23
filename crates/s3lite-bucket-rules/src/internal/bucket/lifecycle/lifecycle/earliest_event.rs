use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_marshal, xml_new_decoder, xml_start,
};
use crate::internal::bucket::lifecycle::rule::{DISABLED, Rule};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use crate::internal::bucket::object::lock;
use crate::internal::bucket::replication;
use chrono::{TimeZone, Utc};
use crate::internal::bucket::lifecycle::lifecycle::lifecycle_event::event_order;
use crate::internal::bucket::lifecycle::lifecycle::constants::NONE_ACTION;
use crate::internal::bucket::lifecycle::lifecycle::event::Event;

/// The event to act on first, or the no-op event when there is none.
pub(super) fn earliest_event(mut events: Vec<Event>, now: Timestamp) -> Event {
    if events.is_empty() {
        return Event { action: NONE_ACTION, ..Default::default() };
    }
    // slices.SortFunc (Go uses insertion sort for n <= 12, replicated here since the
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
    let expiry_time = mod_time + chrono::Duration::hours(24 * (days as i64 + 1));
    // t.Truncate(24 * time.Hour)
    Timestamp(Utc.from_utc_datetime(&expiry_time.date_naive().and_time(chrono::NaiveTime::MIN)))
}

// w.Set(k, v) on the response header map; a value `http` rejects is not set.
pub(super) fn set_header(w: &mut http::HeaderMap, key: &str, text: &str) {
    if let (Ok(key), Ok(text)) = (http::HeaderName::from_bytes(key.as_bytes()), http::HeaderValue::from_str(text)) {
        w.insert(key, text);
    }
}
