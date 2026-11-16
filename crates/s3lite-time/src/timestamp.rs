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
use std::time::Duration;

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
    /// The instant `sec` seconds and `nsec` nanoseconds after the Unix epoch; `nsec` may lie outside `0..1e9` (it carries
    /// into the seconds, like Go's `time.Unix`). Out of range values give the zero time.
    pub fn from_secs_nanos(sec: i64, nsec: i64) -> Timestamp {
        let secs = sec.saturating_add(nsec.div_euclid(1_000_000_000));
        Timestamp::from_unix(secs, nsec.rem_euclid(1_000_000_000) as u32).unwrap_or_default()
    }
    /// The instant `ms` milliseconds after the Unix epoch.
    pub fn from_unix_millis(ms: i64) -> Timestamp {
        Timestamp::from_secs_nanos(ms.div_euclid(1000), ms.rem_euclid(1000) * 1_000_000)
    }
    /// Time elapsed since this instant (zero if it lies in the future; saturates at about 292 years like Go).
    pub fn elapsed(&self) -> Duration {
        Timestamp::now().saturating_duration_since(*self)
    }
    /// Time left until this instant (zero if it has passed).
    pub fn until_now(&self) -> Duration {
        self.saturating_duration_since(Timestamp::now())
    }
    /// `self - earlier`, zero when `earlier` is later; saturates at `i64::MAX` nanoseconds (about 292 years) like Go's `Sub`.
    pub fn saturating_duration_since(&self, earlier: impl Into<Timestamp>) -> Duration {
        let d = (self.nanos() - earlier.into().nanos()).clamp(0, i64::MAX as i128);
        Duration::from_nanos(d as u64)
    }
    /// Rounds down to a multiple of `d` counted from the zero time (year 1), not from the Unix epoch, like Go's `Truncate`.
    pub fn truncate(&self, d: Duration) -> Timestamp {
        let m = d.as_nanos() as i128;
        if m == 0 {
            return *self;
        }
        let n = self.nanos() - ZERO_TIME_UNIX as i128 * 1_000_000_000;
        Timestamp::from_nanos(n - n.rem_euclid(m) + ZERO_TIME_UNIX as i128 * 1_000_000_000)
    }
    /// Rounds to the nearest multiple of `d` counted from the zero time (halves round up), like Go's `Round`.
    pub fn round(&self, d: Duration) -> Timestamp {
        let m = d.as_nanos() as i128;
        if m == 0 {
            return *self;
        }
        let z = ZERO_TIME_UNIX as i128 * 1_000_000_000;
        let n = self.nanos() - z;
        let r = n.rem_euclid(m);
        Timestamp::from_nanos(if r + r < m { n - r + z } else { n + m - r + z })
    }
    /// Go's `AddDate`: the year, month and day are advanced and out-of-range days carry into the next month.
    pub fn add_date(&self, years: i64, months: i64, days: i64) -> Timestamp {
        let total = (self.0.year() as i64 + years) * 12 + self.0.month0() as i64 + months;
        let (y, m) = (total.div_euclid(12) as i32, total.rem_euclid(12) as u32 + 1);
        let first = chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_default();
        let date = first + CDuration::days(self.0.day() as i64 - 1 + days);
        Timestamp(Utc.from_utc_datetime(&date.and_time(self.0.time())))
    }
    /// `YYYY-MM-DDTHH:MM:SSZ` (Go's `time.RFC3339` of a UTC time).
    pub fn to_rfc3339_secs(&self) -> String {
        self.0.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    }
    /// `Mon, 02 Jan 2006 15:04:05 GMT` (Go's `http.TimeFormat`).
    pub fn to_http_date(&self) -> String {
        self.0.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
    }
    /// Parses RFC 3339 text (fraction and zone offset optional); the result is the UTC instant.
    pub fn parse_rfc3339(s: &str) -> Result<Timestamp, chrono::ParseError> {
        DateTime::parse_from_rfc3339(s).map(|t| Timestamp(t.with_timezone(&Utc)))
    }
    /// `YYYYMMDDTHHMMSSZ` (the `X-Amz-Date` of a signed request).
    pub fn to_iso8601_basic(&self) -> String {
        self.0.format("%Y%m%dT%H%M%SZ").to_string()
    }
    /// `YYYYMMDD` (the date of a signature scope).
    pub fn to_date_stamp(&self) -> String {
        self.0.format("%Y%m%d").to_string()
    }
    /// Parses exactly `YYYYMMDDTHHMMSSZ`.
    pub fn parse_iso8601_basic(s: &str) -> Result<Timestamp, chrono::ParseError> {
        let t = chrono::NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%SZ")?;
        Self::exact(Timestamp(Utc.from_utc_datetime(&t)), s, Timestamp::to_iso8601_basic)
    }
    /// Parses exactly `YYYYMMDD` (midnight UTC).
    pub fn parse_date_stamp(s: &str) -> Result<Timestamp, chrono::ParseError> {
        let t = chrono::NaiveDate::parse_from_str(s, "%Y%m%d")?.and_time(chrono::NaiveTime::MIN);
        Self::exact(Timestamp(Utc.from_utc_datetime(&t)), s, Timestamp::to_date_stamp)
    }
    // chrono accepts short fields ("2006011"): the text must be what the layout prints, like Go's strict parse.
    fn exact(t: Timestamp, s: &str, print: fn(&Timestamp) -> String) -> Result<Timestamp, chrono::ParseError> {
        match print(&t) == s {
            true => Ok(t),
            false => Err(chrono::NaiveDate::parse_from_str("", "%Y").unwrap_err()),
        }
    }
    fn nanos(&self) -> i128 {
        self.0.timestamp() as i128 * 1_000_000_000 + self.0.timestamp_subsec_nanos() as i128
    }
    fn from_nanos(n: i128) -> Timestamp {
        Timestamp::from_secs_nanos(n.div_euclid(1_000_000_000) as i64, n.rem_euclid(1_000_000_000) as i64)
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
impl Add<Duration> for Timestamp {
    type Output = Timestamp;
    fn add(self, d: Duration) -> Timestamp {
        Timestamp::from_nanos(self.nanos() + d.as_nanos() as i128)
    }
}
impl Sub<Duration> for Timestamp {
    type Output = Timestamp;
    fn sub(self, d: Duration) -> Timestamp {
        Timestamp::from_nanos(self.nanos() - d.as_nanos() as i128)
    }
}
impl Add<Duration> for &Timestamp {
    type Output = Timestamp;
    fn add(self, d: Duration) -> Timestamp {
        *self + d
    }
}
impl Sub<Duration> for &Timestamp {
    type Output = Timestamp;
    fn sub(self, d: Duration) -> Timestamp {
        *self - d
    }
}
impl AddAssign<Duration> for Timestamp {
    fn add_assign(&mut self, d: Duration) {
        *self = *self + d;
    }
}
impl SubAssign<Duration> for Timestamp {
    fn sub_assign(&mut self, d: Duration) {
        *self = *self - d;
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

