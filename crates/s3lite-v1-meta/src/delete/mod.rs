//! A stand-in that deletes nothing: the failing-first run of the tests of the deletes.
use anyhow::anyhow;
use s3lite_ports::ports::metadata::Deleted;
use s3lite_stored_model::Journal;
use s3lite_types::cmd::FileInfo;

use crate::format::V1MetadataFormat;

pub(crate) fn delete_version(_: &V1MetadataFormat, _: &mut Journal, _: &FileInfo) -> anyhow::Result<String> {
    Err(anyhow!("not written yet"))
}

pub(crate) fn without_versions(
    _: &V1MetadataFormat,
    _: &[u8],
    _: &[FileInfo],
    _: bool,
) -> anyhow::Result<Deleted> {
    Err(anyhow!("not written yet"))
}

pub(crate) fn with_renamed_version(
    _: &V1MetadataFormat,
    _: &[u8],
    _: &FileInfo,
    _: bool,
) -> anyhow::Result<s3lite_ports::ports::metadata::Renamed> {
    Err(anyhow!("not written yet"))
}
