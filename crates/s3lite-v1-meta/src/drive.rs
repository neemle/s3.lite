//! The codec of the `xl.meta` of a drive: the metadata port over the current on-disk format, in the spelling of
//! internal keys the server writes.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{XL_V1_SECTION_MSGP, XlMetaSettings};

use crate::{V1MetadataFormat, V1Naming};

/// The naming of a server whose compatibility profile writes `profile` and whose drive is set to write `written`.
/// Internal keys are read in either spelling; the default profile reads the one of every vendor name.
pub fn drive_naming(written: MetaPrefix, profile: MetaPrefix) -> V1Naming {
    let user = written.to_stored("x-s3lite-meta-").into_owned();
    let read = vec![MetaPrefix::S3lite.lower().to_string(), profile.lower().to_string()];
    let naming = V1Naming::new(written.lower(), read).user_metadata_written_as(user);
    if profile == MetaPrefix::S3lite {
        naming.accepting_any_vendor()
    } else {
        naming
    }
}

fn now_ns() -> i64 {
    Timestamp::now().unix_nanos()
}

/// The codec of a drive with the given settings; settings that are the default read as the server of the process does.
pub fn drive_format(settings: XlMetaSettings) -> V1MetadataFormat {
    // the server looks its internal keys up in its own spelling, whatever the drive writes
    let naming = drive_naming(settings.meta_prefix, MetaPrefix::default())
        .read_as(MetaPrefix::S3lite.lower())
        .legacy_section_named(XL_V1_SECTION_MSGP.get());
    // a limit below zero admits no version, as the server counts it
    let max_versions = usize::try_from(settings.max_versions.max(0)).unwrap_or(usize::MAX);
    V1MetadataFormat::new(naming, max_versions, now_ns).written_by(settings.version_unix)
}
