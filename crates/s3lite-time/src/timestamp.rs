//! `Timestamp`: Go's `time.Timestamp` value semantics on top of chrono.
//!
//! Go's zero `time.Timestamp{}` is 0001-01-01T00:00:00Z (year 1) and `IsZero()` is true for that value only; the
//! Unix epoch is an ordinary instant. chrono's `DateTime<Utc>` defaults to the epoch and cannot be given another
//! `Default`, so `Timestamp` is a transparent newtype whose `Default` is Go's zero time. Reads go through `Deref`
//! (`t.timestamp()`, `t.year()`, ...), the single conversion boundary with chrono/std is `From`/`Into`
//! (`Timestamp::from(chrono_dt)`, `chrono_dt.into()`, `*t` / `t.0` back) and `SystemTime`.
//!
//! Serde writes and reads Go's `json.Marshal` spelling (RFC 3339 with the fraction's trailing zeros trimmed,
//! the zero time as `0001-01-01T00:00:00Z`).
use chrono::{DateTime, Datelike as _, Duration as CDuration, TimeZone, Timelike as _, Utc};
use std::ops::{Add, AddAssign, Deref, Sub, SubAssign};

/// Seconds between the unix epoch and Go's zero time (0001-01-01T00:00:00Z).
pub const ZERO_TIME_UNIX: i64 = -62135596800;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub DateTime<Utc>);

impl Timestamp {
    /// The current instant.
    pub fn now() -> Timestamp {
        Timestamp(Utc::now())
    }
    /// Go's `time.RFC3339Nano` in UTC (a fraction only when non-zero, no trailing zeros).
    pub fn to_rfc3339_nano(&self) -> String {
        go_rfc3339_nano(self)
    }
    /// Go's `time.Timestamp{}`.
    pub fn zero() -> Timestamp {
        Timestamp(Utc.timestamp_opt(ZERO_TIME_UNIX, 0).single().unwrap_or_default())
    }
    /// The Unix epoch (1970-01-01T00:00:00Z), a real instant (Go `time.Unix(0, 0)`).
    pub fn epoch() -> Timestamp {
        Timestamp(DateTime::<Utc>::default())
    }
    pub fn from_unix(sec: i64, nsec: u32) -> Option<Timestamp> {
        Utc.timestamp_opt(sec, nsec).single().map(Timestamp)
    }
    pub fn into_chrono(self) -> DateTime<Utc> {
        self.0
    }
    pub fn is_go_zero(&self) -> bool {
        self.0.timestamp() == ZERO_TIME_UNIX && chrono::Timelike::nanosecond(&self.0) == 0
    }
    /// Is this the zero time (0001-01-01T00:00:00Z, the `Default`)? The Unix epoch is an ordinary instant.
    pub fn is_zero(&self) -> bool {
        self.is_go_zero()
    }
    /// Is this instant strictly before `other`?
    pub fn is_before(&self, other: impl Into<Timestamp>) -> bool {
        *self < other.into()
    }
    /// Is this instant strictly after `other`?
    pub fn is_after(&self, other: impl Into<Timestamp>) -> bool {
        *self > other.into()
    }
    /// Is this the same instant as `other`?
    pub fn is_equal(&self, other: impl Into<Timestamp>) -> bool {
        *self == other.into()
    }
    /// Seconds since the Unix epoch.
    pub fn unix(&self) -> i64 {
        self.0.timestamp()
    }
    /// Nanoseconds since the Unix epoch; wraps outside 1678..2262 like Go's `UnixNano`.
    pub fn unix_nanos(&self) -> i64 {
        self.0.timestamp().wrapping_mul(1_000_000_000).wrapping_add(self.0.timestamp_subsec_nanos() as i64)
    }
    /// Milliseconds since the Unix epoch.
    pub fn unix_millis(&self) -> i64 {
        self.0.timestamp().wrapping_mul(1000).wrapping_add((self.0.timestamp_subsec_nanos() / 1_000_000) as i64)
    }
    /// Microseconds since the Unix epoch.
    pub fn unix_micros(&self) -> i64 {
        self.0.timestamp().wrapping_mul(1_000_000).wrapping_add((self.0.timestamp_subsec_nanos() / 1_000) as i64)
    }
}

impl From<&Timestamp> for Timestamp {
    fn from(t: &Timestamp) -> Timestamp {
        *t
    }
}

impl Default for Timestamp {
    fn default() -> Self {
        Timestamp::zero()
    }
}

impl Deref for Timestamp {
    type Target = DateTime<Utc>;
    fn deref(&self) -> &DateTime<Utc> {
        &self.0
    }
}

impl std::fmt::Debug for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.0, f)
    }
}
impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl From<DateTime<Utc>> for Timestamp {
    fn from(t: DateTime<Utc>) -> Timestamp {
        Timestamp(t)
    }
}
impl From<DateTime<chrono::FixedOffset>> for Timestamp {
    fn from(t: DateTime<chrono::FixedOffset>) -> Timestamp {
        Timestamp(t.with_timezone(&Utc))
    }
}
impl From<DateTime<chrono::Local>> for Timestamp {
    fn from(t: DateTime<chrono::Local>) -> Timestamp {
        Timestamp(t.with_timezone(&Utc))
    }
}
impl From<Timestamp> for DateTime<Utc> {
    fn from(t: Timestamp) -> DateTime<Utc> {
        t.0
    }
}
impl From<std::time::SystemTime> for Timestamp {
    fn from(t: std::time::SystemTime) -> Timestamp {
        Timestamp(DateTime::<Utc>::from(t))
    }
}
impl From<Timestamp> for std::time::SystemTime {
    fn from(t: Timestamp) -> std::time::SystemTime {
        std::time::SystemTime::from(t.0)
    }
}

impl PartialEq<DateTime<Utc>> for Timestamp {
    fn eq(&self, o: &DateTime<Utc>) -> bool {
        self.0 == *o
    }
}
impl PartialEq<Timestamp> for DateTime<Utc> {
    fn eq(&self, o: &Timestamp) -> bool {
        *self == o.0
    }
}
impl PartialOrd<DateTime<Utc>> for Timestamp {
    fn partial_cmp(&self, o: &DateTime<Utc>) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(o)
    }
}
impl PartialOrd<Timestamp> for DateTime<Utc> {
    fn partial_cmp(&self, o: &Timestamp) -> Option<std::cmp::Ordering> {
        self.partial_cmp(&o.0)
    }
}

impl Sub<Timestamp> for Timestamp {
    type Output = CDuration;
    fn sub(self, o: Timestamp) -> CDuration {
        self.0 - o.0
    }
}
impl Sub<DateTime<Utc>> for Timestamp {
    type Output = CDuration;
    fn sub(self, o: DateTime<Utc>) -> CDuration {
        self.0 - o
    }
}
impl Sub<Timestamp> for DateTime<Utc> {
    type Output = CDuration;
    fn sub(self, o: Timestamp) -> CDuration {
        self - o.0
    }
}
impl Sub<CDuration> for Timestamp {
    type Output = Timestamp;
    fn sub(self, d: CDuration) -> Timestamp {
        Timestamp(self.0 - d)
    }
}
impl Add<CDuration> for Timestamp {
    type Output = Timestamp;
    fn add(self, d: CDuration) -> Timestamp {
        Timestamp(self.0 + d)
    }
}
impl AddAssign<CDuration> for Timestamp {
    fn add_assign(&mut self, d: CDuration) {
        self.0 += d;
    }
}
impl SubAssign<CDuration> for Timestamp {
    fn sub_assign(&mut self, d: CDuration) {
        self.0 -= d;
    }
}

/// Formats like Go's `time.RFC3339Nano` in UTC (a fraction only when non-zero, no trailing zeros).
fn go_rfc3339_nano(t: &Timestamp) -> String {
    let s = t.0.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    match s.find('.') {
        Some(dot) => {
            let (head, tail) = s.split_at(dot);
            let frac = tail[1..tail.len() - 1].trim_end_matches('0');
            if frac.is_empty() {
                format!("{}Z", head)
            } else {
                format!("{}.{}Z", head, frac)
            }
        }
        None => s,
    }
}

impl serde::Serialize for Timestamp {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&go_rfc3339_nano(self))
    }
}

impl<'de> serde::Deserialize<'de> for Timestamp {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Timestamp, D::Error> {
        // Go's UnmarshalJSON treats `null` as a no-op: the value stays the zero time.
        let s = match <Option<String> as serde::Deserialize>::deserialize(d)? {
            Some(s) => s,
            None => return Ok(Timestamp::zero()),
        };
        let t = DateTime::parse_from_rfc3339(&s).map_err(serde::de::Error::custom)?;
        Ok(Timestamp(t.with_timezone(&Utc)))
    }
}

impl std::borrow::Borrow<DateTime<Utc>> for Timestamp {
    fn borrow(&self) -> &DateTime<Utc> {
        &self.0
    }
}

impl chrono::Datelike for Timestamp {
    fn year(&self) -> i32 {
        self.0.year()
    }
    fn month(&self) -> u32 {
        self.0.month()
    }
    fn month0(&self) -> u32 {
        self.0.month0()
    }
    fn day(&self) -> u32 {
        self.0.day()
    }
    fn day0(&self) -> u32 {
        self.0.day0()
    }
    fn ordinal(&self) -> u32 {
        self.0.ordinal()
    }
    fn ordinal0(&self) -> u32 {
        self.0.ordinal0()
    }
    fn weekday(&self) -> chrono::Weekday {
        self.0.weekday()
    }
    fn iso_week(&self) -> chrono::IsoWeek {
        self.0.iso_week()
    }
    fn with_year(&self, year: i32) -> Option<Timestamp> {
        self.0.with_year(year).map(Timestamp)
    }
    fn with_month(&self, month: u32) -> Option<Timestamp> {
        self.0.with_month(month).map(Timestamp)
    }
    fn with_month0(&self, month0: u32) -> Option<Timestamp> {
        self.0.with_month0(month0).map(Timestamp)
    }
    fn with_day(&self, day: u32) -> Option<Timestamp> {
        self.0.with_day(day).map(Timestamp)
    }
    fn with_day0(&self, day0: u32) -> Option<Timestamp> {
        self.0.with_day0(day0).map(Timestamp)
    }
    fn with_ordinal(&self, ordinal: u32) -> Option<Timestamp> {
        self.0.with_ordinal(ordinal).map(Timestamp)
    }
    fn with_ordinal0(&self, ordinal0: u32) -> Option<Timestamp> {
        self.0.with_ordinal0(ordinal0).map(Timestamp)
    }
}

impl chrono::Timelike for Timestamp {
    fn hour(&self) -> u32 {
        self.0.hour()
    }
    fn minute(&self) -> u32 {
        self.0.minute()
    }
    fn second(&self) -> u32 {
        self.0.second()
    }
    fn nanosecond(&self) -> u32 {
        self.0.nanosecond()
    }
    fn with_hour(&self, hour: u32) -> Option<Timestamp> {
        self.0.with_hour(hour).map(Timestamp)
    }
    fn with_minute(&self, min: u32) -> Option<Timestamp> {
        self.0.with_minute(min).map(Timestamp)
    }
    fn with_second(&self, sec: u32) -> Option<Timestamp> {
        self.0.with_second(sec).map(Timestamp)
    }
    fn with_nanosecond(&self, nano: u32) -> Option<Timestamp> {
        self.0.with_nanosecond(nano).map(Timestamp)
    }
}

