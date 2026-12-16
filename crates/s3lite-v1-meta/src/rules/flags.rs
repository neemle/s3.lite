use chrono::NaiveDateTime;
use s3lite_stored_model::{ObjectVersion, Version, VersionFlags};

use crate::naming::V1Naming;

const RESTORE: &[u8] = b"x-amz-restore";
const ONGOING: &str = "ongoing-request";
const EXPIRY: &str = "expiry-date";
const DONE: [&str; 2] = ["false", "\"false\""];
const HTTP_DATES: [&str; 2] = ["%a, %d %b %Y %H:%M:%S GMT", "%a, %-d %b %Y %H:%M:%S GMT"];

fn http_date(text: &str) -> Option<NaiveDateTime> {
    let parsed = NaiveDateTime::parse_from_str(text, HTTP_DATES[0]).ok()?;
    let exact = HTTP_DATES.iter().any(|form| parsed.format(form).to_string() == text);
    Some(parsed).filter(|_| exact)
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
    let mut states = user.filter(|(key, _)| key.eq_ignore_ascii_case(RESTORE));
    states.any(|(_, value)| {
        let until = restores_until(value).and_then(|date| date.and_utc().timestamp_nanos_opt());
        until.is_some_and(|expiry| expiry > now_ns)
    })
}

fn data_on_drive(naming: &V1Naming, object: &ObjectVersion, now_ns: i64) -> bool {
    let system = object.system.as_deref().unwrap_or_default();
    let status = naming.find(system, "transition-status");
    !status.is_some_and(|(_, value)| value == b"complete") || restored(object, now_ns)
}

pub(super) fn of(naming: &V1Naming, version: &Version, now_ns: i64) -> VersionFlags {
    let marked = |name| naming.find(version.system(), name).is_some();
    match version {
        Version::Object(object) => VersionFlags {
            free_version: false,
            data_on_drive: data_on_drive(naming, object, now_ns),
            inline_data: marked("inline-data"),
        },
        Version::DeleteMarker(_) => VersionFlags {
            free_version: marked("free-version"),
            ..VersionFlags::default()
        },
        Version::Legacy(_) | Version::Unreadable(_) => VersionFlags::default(),
    }
}
