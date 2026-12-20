//! The file info of one version of a drive, read from the versions the drive was loaded as: with the repairs of the load, the
//! errors of the version it names and the position it has among the versions as the server counts them.
use anyhow::Result;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_stored_model::{Journal, VersionEntry};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, StorageError, XlMetaSettings, requested_version_bytes};
use s3lite_v1_meta::{drive_format, load_failure};

/// The file info of one version entry alone, as it lists: an entry that cannot be read is the error of its reading.
pub(super) fn entry_info(entry: &VersionEntry, object: ObjectRef<'_>) -> Result<FileInfo> {
    let format = drive_format(XlMetaSettings::default());
    let record = format.encode(&Journal { versions: vec![entry.clone()], ..Default::default() }).map_err(load_failure)?;
    // A free version of tiered data is not listed with the versions: it is read by the id it has.
    if entry.flags.free_version {
        let version_id = uuid::Uuid::from_bytes(entry.listed.id.0).to_string();
        let request = FileInfoRequest { volume: object.bucket, path: object.object, version_id: &version_id, incl_free_vers: true, all_parts: true };
        return format.file_info(&record, &request, false);
    }
    let listed = format.list_versions(&record, object.bucket, object.object, true).map_err(|failure| failure.into_error())?;
    listed.into_iter().next().ok_or_else(|| anyhow::Error::from(StorageError::FileVersionNotFound))
}

/// The file info of the version `version_id` of a drive, with where it stands among the versions that count: the free versions
/// of tiered data do not, and are only found by their own id.
pub(super) fn drive_file_info(journal: &Journal, object: ObjectRef<'_>, version_id: &str, read_data: bool) -> Result<FileInfo> {
    let wanted = requested_version_bytes(version_id)?;
    let counted = journal.versions.iter().filter(|entry| !entry.flags.free_version).count() as isize;
    let mut successor_ns = 0;
    let mut is_latest = true;
    let mut found = None;
    for entry in &journal.versions {
        let id = entry.listed.id.0;
        if id == wanted {
            found = Some(entry);
            break;
        }
        if !entry.flags.free_version {
            is_latest = false;
            successor_ns = entry.listed.modified_ns;
        }
    }
    let entry = found.ok_or_else(|| anyhow::Error::from(StorageError::FileVersionNotFound))?;
    let mut info = entry_info(entry, object)?;
    info.is_latest = is_latest;
    info.num_versions = counted;
    if successor_ns != 0 {
        info.successor_mod_time = Timestamp::from_secs_nanos(successor_ns.div_euclid(1_000_000_000), successor_ns.rem_euclid(1_000_000_000));
    }
    if read_data {
        info.data = drive_format(XlMetaSettings::default()).inline_shard(journal, entry.listed.id).map(<[u8]>::to_vec);
    }
    Ok(info)
}
