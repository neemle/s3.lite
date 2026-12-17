//! The codec of the `xl.meta` of a drive: the metadata port over the current on-disk format, in the spelling of
//! internal keys the server writes.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_ports::ports::storage::VersionLoc;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, XL_V1_SECTION_MSGP, XlMetaSettings};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_v1_meta::{V1MetadataFormat, V1Naming};

/// The naming of a server whose compatibility profile writes `profile` and whose drive is set to write `written`.
/// Internal keys are read in either spelling; the default profile reads the one of every vendor name.
pub(super) fn naming(written: MetaPrefix, profile: MetaPrefix) -> V1Naming {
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

pub(super) fn metadata_format(settings: XlMetaSettings) -> V1MetadataFormat {
    // the server looks its internal keys up in its own spelling, whatever the drive writes
    let naming = naming(settings.meta_prefix, MetaPrefix::default())
        .read_as(MetaPrefix::S3lite.lower())
        .legacy_section_named(XL_V1_SECTION_MSGP.get());
    let max_versions = usize::try_from(settings.max_versions).unwrap_or(usize::MAX);
    V1MetadataFormat::new(naming, max_versions, now_ns)
}

/// The version of the record at `loc`, with all its parts.
pub(super) fn read_file_info(
    settings: XlMetaSettings,
    record: &[u8],
    loc: &VersionLoc,
    options: &ReadOptions,
) -> anyhow::Result<FileInfo> {
    let request = FileInfoRequest {
        volume: &loc.path.volume,
        path: &loc.path.path,
        version_id: &loc.version_id,
        incl_free_vers: options.incl_free_versions,
        all_parts: true,
    };
    metadata_format(settings).file_info(record, &request, options.read_data)
}
