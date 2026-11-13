//! serde adapter for a Go `time.Time` JSON field (`#[serde(with = "crate::vendor::time::go_json")]`).
//!
//! The port keeps the unix epoch (chrono's `Default`) for an unset time, Go's zero `time.Time` is year 1 and
//! marshals as `0001-01-01T00:00:00Z`. Go clients (mc, madmin-go) compare against that spelling and the
//! admin APIs of Go servers send it: serialize an unset time as year 1, and read year 1 back as the unset
//! epoch so `IsZero` checks, msgp (which maps year 1 to the epoch as well) and JSON agree. Other values use
//! Go's RFC 3339 spelling with trailing zeros of the fraction trimmed.
use chrono::{DateTime, Datelike, SecondsFormat, Timelike, Utc};
use serde::{Deserialize, Deserializer, Serializer};

/// goRFC3339Nano formats like Go's `time.RFC3339Nano` in UTC (a fraction only when non-zero, no trailing zeros).
pub fn goRFC3339Nano(t: &DateTime<Utc>) -> String {
    let t = if t.timestamp() == 0 && t.timestamp_subsec_nanos() == 0 { chrono::TimeZone::timestamp_opt(&chrono::Utc, -62135596800, 0).single().unwrap_or_default() } else { *t };
    let s = t.to_rfc3339_opts(SecondsFormat::Nanos, true);
    // 2006-01-02T15:04:05.000000000Z -> trim zeros of the fraction (and the dot)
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

pub fn serialize<S: Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&goRFC3339Nano(t))
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
    let s = String::deserialize(d)?;
    let t = DateTime::parse_from_rfc3339(&s).map_err(serde::de::Error::custom)?.with_timezone(&Utc);
    if t.year() == 1 && t.month() == 1 && t.day() == 1 && t.num_seconds_from_midnight() == 0 && t.nanosecond() == 0 {
        return Ok(DateTime::<Utc>::default());
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[derive(serde::Serialize, serde::Deserialize, Default, PartialEq, Debug)]
    struct W {
        #[serde(with = "super")]
        t: DateTime<Utc>,
    }

    #[test]
    fn unset_time_is_go_zero_in_json() {
        let w = W::default();
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"0001-01-01T00:00:00Z"}"#);
        let back: W = serde_json::from_str(r#"{"t":"0001-01-01T00:00:00Z"}"#).unwrap();
        assert_eq!(back, W::default());
    }

    #[test]
    fn real_times_use_go_spelling() {
        let w = W { t: Utc.timestamp_opt(1_700_000_000, 120_000_000).unwrap() };
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20.12Z"}"#);
        let w = W { t: Utc.timestamp_opt(1_700_000_000, 0).unwrap() };
        assert_eq!(serde_json::to_string(&w).unwrap(), r#"{"t":"2023-11-14T22:13:20Z"}"#);
    }
}
