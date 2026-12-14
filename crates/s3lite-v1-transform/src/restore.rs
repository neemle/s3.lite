//! The restore entry of a version (node 3D section 4, grammar of node 1A section 2).

use chrono::{DateTime, Datelike, NaiveDateTime};
use s3lite_stored_model::{RestoreState, TransformError};

const ONGOING: &str = "ongoing-request";
const EXPIRY: &str = "expiry-date";

/// The written form of a date, and the one with a day of a single digit that is also read.
const DATE: &str = "%a, %d %b %Y %H:%M:%S GMT";
const SHORT_DATE: &str = "%a, %-d %b %Y %H:%M:%S GMT";

fn expiry(entry: &str) -> Option<RestoreState> {
    let (name, value) = entry.split_once('=')?;
    if name.trim() != EXPIRY {
        return None;
    }
    let date = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value);
    let parsed = NaiveDateTime::parse_from_str(date, DATE).ok()?;
    let exact = [DATE, SHORT_DATE]
        .iter()
        .any(|form| parsed.format(form).to_string() == date);
    exact.then(|| RestoreState::Restored {
        expires_unix: parsed.and_utc().timestamp(),
    })
}

pub(crate) fn read(value: &str) -> Option<RestoreState> {
    let (first, second) = value
        .split_once(',')
        .map_or((value, None), |(first, second)| (first, Some(second)));
    let (name, flag) = first.split_once('=')?;
    if name.trim() != ONGOING {
        return None;
    }
    match (flag, second) {
        ("true" | "\"true\"", None) => Some(RestoreState::Ongoing),
        ("false" | "\"false\"", Some(rest)) => expiry(rest),
        _ => None,
    }
}

pub(crate) fn write(state: RestoreState) -> Result<String, TransformError> {
    let RestoreState::Restored { expires_unix } = state else {
        return Ok(format!("{ONGOING}=\"true\""));
    };
    let date = DateTime::from_timestamp(expires_unix, 0).filter(|date| (0..=9999).contains(&date.year()));
    let date = date.ok_or(TransformError::Invalid("expiry date"))?.format(DATE);
    Ok(format!("{ONGOING}=\"false\", {EXPIRY}=\"{date}\""))
}
