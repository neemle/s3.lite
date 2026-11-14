//! `Time`: Go's `time.Time` value semantics on top of chrono (re-exported as `vendor::time::Time`).
//!
//! Go's zero `time.Time{}` is 0001-01-01T00:00:00Z (year 1) and `IsZero()` is true for that value only; the
//! Unix epoch is an ordinary instant. chrono's `DateTime<Utc>` defaults to the epoch and cannot be given another
//! `Default`, so `Time` is a transparent newtype whose `Default` is Go's zero time. Reads go through `Deref`
//! (`t.timestamp()`, `t.year()`, ...), the single conversion boundary with chrono/std is `From`/`Into`
//! (`Time::from(chrono_dt)`, `chrono_dt.into()`, `*t` / `t.0` back) and `SystemTime`.
//!
//! Serde writes and reads Go's `json.Marshal` spelling (RFC 3339 with the fraction's trailing zeros trimmed,
//! the zero time as `0001-01-01T00:00:00Z`).
use chrono::{DateTime, Datelike as _, Duration as CDuration, TimeZone, Timelike as _, Utc};
use std::ops::{Add, AddAssign, Deref, Sub, SubAssign};

/// Seconds between the unix epoch and Go's zero time (0001-01-01T00:00:00Z).
pub const ZeroTimeUnix: i64 = -62135596800;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub DateTime<Utc>);

impl Time {
    /// Go's `time.Time{}`.
    pub fn zero() -> Time {
        Time(Utc.timestamp_opt(ZeroTimeUnix, 0).single().unwrap_or_default())
    }
    /// The Unix epoch (1970-01-01T00:00:00Z), a real instant (Go `time.Unix(0, 0)`).
    pub fn epoch() -> Time {
        Time(DateTime::<Utc>::default())
    }
    pub fn from_unix(sec: i64, nsec: u32) -> Option<Time> {
        Utc.timestamp_opt(sec, nsec).single().map(Time)
    }
    pub fn into_chrono(self) -> DateTime<Utc> {
        self.0
    }
    pub fn is_go_zero(&self) -> bool {
        self.0.timestamp() == ZeroTimeUnix && chrono::Timelike::nanosecond(&self.0) == 0
    }
}

impl Default for Time {
    fn default() -> Self {
        Time::zero()
    }
}

impl Deref for Time {
    type Target = DateTime<Utc>;
    fn deref(&self) -> &DateTime<Utc> {
        &self.0
    }
}

impl std::fmt::Debug for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.0, f)
    }
}
impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl From<DateTime<Utc>> for Time {
    fn from(t: DateTime<Utc>) -> Time {
        Time(t)
    }
}
impl From<DateTime<chrono::FixedOffset>> for Time {
    fn from(t: DateTime<chrono::FixedOffset>) -> Time {
        Time(t.with_timezone(&Utc))
    }
}
impl From<DateTime<chrono::Local>> for Time {
    fn from(t: DateTime<chrono::Local>) -> Time {
        Time(t.with_timezone(&Utc))
    }
}
impl From<Time> for DateTime<Utc> {
    fn from(t: Time) -> DateTime<Utc> {
        t.0
    }
}
impl From<std::time::SystemTime> for Time {
    fn from(t: std::time::SystemTime) -> Time {
        Time(DateTime::<Utc>::from(t))
    }
}
impl From<Time> for std::time::SystemTime {
    fn from(t: Time) -> std::time::SystemTime {
        std::time::SystemTime::from(t.0)
    }
}

impl PartialEq<DateTime<Utc>> for Time {
    fn eq(&self, o: &DateTime<Utc>) -> bool {
        self.0 == *o
    }
}
impl PartialEq<Time> for DateTime<Utc> {
    fn eq(&self, o: &Time) -> bool {
        *self == o.0
    }
}
impl PartialOrd<DateTime<Utc>> for Time {
    fn partial_cmp(&self, o: &DateTime<Utc>) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(o)
    }
}
impl PartialOrd<Time> for DateTime<Utc> {
    fn partial_cmp(&self, o: &Time) -> Option<std::cmp::Ordering> {
        self.partial_cmp(&o.0)
    }
}

impl Sub<Time> for Time {
    type Output = CDuration;
    fn sub(self, o: Time) -> CDuration {
        self.0 - o.0
    }
}
impl Sub<DateTime<Utc>> for Time {
    type Output = CDuration;
    fn sub(self, o: DateTime<Utc>) -> CDuration {
        self.0 - o
    }
}
impl Sub<Time> for DateTime<Utc> {
    type Output = CDuration;
    fn sub(self, o: Time) -> CDuration {
        self - o.0
    }
}
impl Sub<CDuration> for Time {
    type Output = Time;
    fn sub(self, d: CDuration) -> Time {
        Time(self.0 - d)
    }
}
impl Add<CDuration> for Time {
    type Output = Time;
    fn add(self, d: CDuration) -> Time {
        Time(self.0 + d)
    }
}
impl AddAssign<CDuration> for Time {
    fn add_assign(&mut self, d: CDuration) {
        self.0 += d;
    }
}
impl SubAssign<CDuration> for Time {
    fn sub_assign(&mut self, d: CDuration) {
        self.0 -= d;
    }
}

/// goRFC3339Nano formats like Go's `time.RFC3339Nano` in UTC (a fraction only when non-zero, no trailing zeros).
pub fn goRFC3339Nano(t: &Time) -> String {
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

impl serde::Serialize for Time {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&goRFC3339Nano(self))
    }
}

impl<'de> serde::Deserialize<'de> for Time {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Time, D::Error> {
        // Go's UnmarshalJSON treats `null` as a no-op: the value stays the zero time.
        let s = match <Option<String> as serde::Deserialize>::deserialize(d)? {
            Some(s) => s,
            None => return Ok(Time::zero()),
        };
        let t = DateTime::parse_from_rfc3339(&s).map_err(serde::de::Error::custom)?;
        Ok(Time(t.with_timezone(&Utc)))
    }
}

impl std::borrow::Borrow<DateTime<Utc>> for Time {
    fn borrow(&self) -> &DateTime<Utc> {
        &self.0
    }
}

impl chrono::Datelike for Time {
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
    fn with_year(&self, year: i32) -> Option<Time> {
        self.0.with_year(year).map(Time)
    }
    fn with_month(&self, month: u32) -> Option<Time> {
        self.0.with_month(month).map(Time)
    }
    fn with_month0(&self, month0: u32) -> Option<Time> {
        self.0.with_month0(month0).map(Time)
    }
    fn with_day(&self, day: u32) -> Option<Time> {
        self.0.with_day(day).map(Time)
    }
    fn with_day0(&self, day0: u32) -> Option<Time> {
        self.0.with_day0(day0).map(Time)
    }
    fn with_ordinal(&self, ordinal: u32) -> Option<Time> {
        self.0.with_ordinal(ordinal).map(Time)
    }
    fn with_ordinal0(&self, ordinal0: u32) -> Option<Time> {
        self.0.with_ordinal0(ordinal0).map(Time)
    }
}

impl chrono::Timelike for Time {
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
    fn with_hour(&self, hour: u32) -> Option<Time> {
        self.0.with_hour(hour).map(Time)
    }
    fn with_minute(&self, min: u32) -> Option<Time> {
        self.0.with_minute(min).map(Time)
    }
    fn with_second(&self, sec: u32) -> Option<Time> {
        self.0.with_second(sec).map(Time)
    }
    fn with_nanosecond(&self, nano: u32) -> Option<Time> {
        self.0.with_nanosecond(nano).map(Time)
    }
}

/// time.Now()
pub fn Now() -> Time {
    Time(Utc::now())
}
