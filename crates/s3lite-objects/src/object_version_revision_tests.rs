use crate::internal::http as xhttp;
use crate::*;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, Revision, UnreadableVersion, Version, VersionEntry, VersionKind};
use s3lite_time::Timestamp;
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::drive_format;
use std::collections::HashMap;

pub(crate) fn object_info() -> FileInfo {
    let mut info = new_file_info("report.csv", 2, 2);
    info.volume = "reports".into();
    info.version_id = "11111111-1111-4111-8111-111111111111".into();
    info.data_dir = "22222222-2222-4222-8222-222222222222".into();
    info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.erasure.index = 1;
    info.size = 4;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 4,
        actual_size: 4,
        ..Default::default()
    }];
    info
}

fn encoded(info: FileInfo) -> VersionEntry {
    let format = drive_format(XlMetaSettings::default());
    let record = format.with_version(&[], &info).unwrap();
    format.decode(&record).unwrap().versions.remove(0)
}

fn revision_of(entry: &VersionEntry) -> Revision {
    drive_format(XlMetaSettings::default()).revision(entry)
}

fn unreadable(body: &[u8]) -> VersionEntry {
    let mut entry = encoded(object_info());
    entry.version = Version::Unreadable(UnreadableVersion { id: entry.listed.id, modified_ns: entry.listed.modified_ns, kind: entry.listed.kind, reason: MetadataError::Damaged, body: body.to_vec() });
    entry
}

mod restore_revision_tests;
mod type_version_tests;
