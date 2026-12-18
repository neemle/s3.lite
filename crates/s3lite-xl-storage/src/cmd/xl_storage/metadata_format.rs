//! The codec of the `xl.meta` of a drive: the metadata port over the current on-disk format, built from the settings
//! of the drive.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_ports::ports::storage::VersionLoc;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, XlMetaSettings};
use s3lite_types::reloc::xl_consts::ReadOptions;

#[cfg(test)]
pub(super) use s3lite_v1_meta::drive_naming as naming;
pub(super) use s3lite_v1_meta::drive_format as metadata_format;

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
