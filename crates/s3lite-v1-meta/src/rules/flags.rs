use chrono::NaiveDateTime;
use s3lite_stored_model::{ObjectVersion, Version, VersionFlags};

use crate::naming::V1Naming;

const RESTORE: &[u8] = b"x-amz-restore";
const DONE: [&str; 2] = [
    "ongoing-request=\"false\", expiry-date=",
    "ongoing-request=false, expiry-date=",
];
const HTTP_DATE: &str = "%a, %d %b %Y %H:%M:%S GMT";

fn expiry_ns(value: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(value).ok()?;
    let date = DONE.iter().find_map(|done| text.strip_prefix(done))?;
    let parsed = NaiveDateTime::parse_from_str(date.trim_matches('"'), HTTP_DATE).ok()?;
    parsed.and_utc().timestamp_nanos_opt()
}

fn restored(object: &ObjectVersion, now_ns: i64) -> bool {
    let user = object.user.iter().flatten();
    let mut states = user.filter(|(key, _)| key.eq_ignore_ascii_case(RESTORE));
    states.any(|(_, value)| expiry_ns(value).is_some_and(|expiry| expiry > now_ns))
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
