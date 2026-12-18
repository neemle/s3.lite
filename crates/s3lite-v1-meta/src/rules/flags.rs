use chrono::{DateTime, NaiveDateTime};
use s3lite_stored_model::{ObjectVersion, Version, VersionFlags};

use crate::naming::V1Naming;

const RESTORE: &[u8] = b"x-amz-restore";
const ONGOING: &str = "ongoing-request";
const EXPIRY: &str = "expiry-date";
const DONE: [&str; 2] = ["false", "\"false\""];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// The day of the month in two digits or, the second, in the fewest.
const HTTP_DATES: [&str; 2] = ["%d %b %Y %H:%M:%S GMT", "%e %b %Y %H:%M:%S GMT"];

/// The date as the server reads it: the weekday has to be a name of one and is not held against the date.
fn http_date(text: &str) -> Option<NaiveDateTime> {
    let (_, rest) = text.split_once(", ").filter(|(day, _)| DAYS.contains(day))?;
    HTTP_DATES.iter().find_map(|form| {
        let parsed = NaiveDateTime::parse_from_str(rest, form).ok()?;
        let printed = parsed.format(form).to_string();
        let padded = form.starts_with("%e") && printed == format!(" {rest}");
        Some(parsed).filter(|_| printed == rest || padded)
    })
}

/// When the copy a restore header speaks of stops being on the drive; None while it is not there.
pub(crate) fn restores_until(value: &[u8]) -> Option<NaiveDateTime> {
    let (ongoing, expiry) = std::str::from_utf8(value).ok()?.split_once(',')?;
    let (name, state) = ongoing.split_once('=')?;
    let (key, date) = expiry.split_once('=')?;
    let complete = name.trim() == ONGOING && key.trim() == EXPIRY && DONE.contains(&state);
    http_date(date.trim_matches('"')).filter(|_| complete)
}

fn restored(object: &ObjectVersion, now_ns: i64) -> bool {
    let user = object.user.iter().flatten();
    let mut states = user.filter(|(key, _)| key.as_slice() == RESTORE);
    let now = DateTime::from_timestamp_nanos(now_ns).naive_utc();
    states.any(|(_, value)| restores_until(value).is_some_and(|until| until > now))
}

fn data_on_drive(naming: &V1Naming, object: &ObjectVersion, now_ns: i64) -> bool {
    let system = object.system.as_deref().unwrap_or_default();
    let status = naming.position(system, "transition-status").map(|at| &system[at]);
    !status.is_some_and(|(_, value)| value == b"complete") || restored(object, now_ns)
}

pub(super) fn of(naming: &V1Naming, version: &Version, now_ns: i64) -> VersionFlags {
    let marked = |name| naming.position(version.system(), name).is_some();
    match version {
        Version::Object(object) => VersionFlags {
            free_version: false,
            data_on_drive: data_on_drive(naming, object, now_ns),
            inline_data: marked("inline-data"),
            ..VersionFlags::default()
        },
        Version::DeleteMarker(_) => VersionFlags {
            free_version: marked("free-version"),
            ..VersionFlags::default()
        },
        Version::Legacy(_) | Version::Unreadable(_) => VersionFlags::default(),
    }
}
