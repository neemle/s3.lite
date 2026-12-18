//! What the tests of the deletes share: the same deletes made by the server's code and by the codec, with the records
//! and the data directories compared.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfo, StorageError, XlMetaSettings, XlMetaV2, needs_version_update};
use s3lite_types::reloc::erasure::TIER_FVID;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

use super::writing_support::{info, server_add};
use crate::drive_format;

pub type Outcome = (Option<Vec<u8>>, Vec<String>);

/// The deletes as the drive made them with the server's code only: each version is deleted, the ones that are not there
/// skipped when asked to, and the inline data of a deleted version dropped.
pub fn server_delete(
    settings: XlMetaSettings,
    record: &[u8],
    file_infos: &[FileInfo],
    skip_missing: bool,
) -> anyhow::Result<Outcome> {
    let mut server = XlMetaV2::with_settings(settings);
    server.load_or_convert(record)?;
    let mut removed = Vec::new();
    for file_info in file_infos {
        let id = if file_info.version_id.is_empty() { "null" } else { file_info.version_id.as_str() };
        // the server hands back the data directory of an object whose purge state it only updates, and the drive trashes
        // it with the version still there: the reference leaves that data where it is
        let updated_in_place = needs_version_update(file_info)
            && !file_info.deleted
            && server.find_version_str(id).is_ok_and(|(_, version)| version.object_v2.is_some());
        let data_dir = match server.delete_version(file_info.clone()) {
            Ok(_) if updated_in_place => continue,
            Ok(data_dir) => data_dir,
            Err(error) => {
                let missing = matches!(error.downcast_ref::<StorageError>(), Some(StorageError::FileVersionNotFound));
                if skip_missing && !file_info.deleted && missing {
                    continue;
                }
                return Err(error);
            }
        };
        if !data_dir.is_empty() {
            server.data.remove(&[id, &data_dir]);
            removed.push(data_dir);
        }
    }
    let left = if server.versions.is_empty() { None } else { Some(server.append_to(Vec::new())?) };
    Ok((left, removed))
}

/// What the two make of the same deletes of the same record: the same record and directories, or the same words of
/// refusal.
pub fn delete_alike(settings: XlMetaSettings, record: &[u8], file_infos: &[FileInfo], skip_missing: bool, case: &str) {
    let expected = server_delete(settings, record, file_infos, skip_missing);
    let found = drive_format(settings).without_versions(record, file_infos, skip_missing);
    match (expected, found) {
        (Ok((record, data_dirs)), Ok(deleted)) => {
            assert_eq!(deleted.record, record, "{case}: the record");
            assert_eq!(deleted.data_dirs, data_dirs, "{case}: the data directories");
        }
        (Err(expected), Err(found)) => assert_eq!(found.to_string(), expected.to_string(), "{case}"),
        (expected, found) => panic!("{case}: the server {expected:?}, the codec {found:?}"),
    }
}

/// The record that adding the versions one after the other makes.
pub fn record_of(settings: XlMetaSettings, file_infos: &[FileInfo]) -> Vec<u8> {
    file_infos
        .iter()
        .fold(Vec::new(), |record, file_info| server_add(settings, &record, file_info).unwrap())
}

/// What a delete of the version asks for.
pub fn removal(id: &str) -> FileInfo {
    FileInfo { version_id: id.to_string(), ..FileInfo::default() }
}

/// An object whose content a tier holds.
pub fn tiered(id: &str, seconds: i64) -> FileInfo {
    let mut found = info(id, seconds);
    found.transition_status = "complete".to_string();
    found.transitioned_obj_name = "tiered-name".to_string();
    found.transition_version_id = "tier-version".to_string();
    found.transition_tier = "COLD".to_string();
    found
}

/// The delete of an object whose content a tier holds, with the id of the free version that tracks it.
pub fn removal_of_tiered(id: &str, free_id: &str) -> FileInfo {
    let mut found = removal(id);
    found.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{TIER_FVID}"), free_id.to_string());
    found
}

pub fn skipping_free_version(mut file_info: FileInfo) -> FileInfo {
    file_info.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}tier-skip-fvid"), String::new());
    file_info
}

/// The record with the body of the version at `place` replaced by one that cannot be read as a whole, and still names the
/// data directory `dir`: the way the server counts the versions that keep their data in a directory reads that name alone.
pub fn naming_only(record: &[u8], place: usize, dir: &str) -> Vec<u8> {
    let mut body = vec![0x82, 0xa4];
    body.extend_from_slice(b"Type");
    body.extend_from_slice(&[0x01, 0xa5]);
    body.extend_from_slice(b"V2Obj");
    body.extend_from_slice(&[0x82, 0xa4]);
    body.extend_from_slice(b"DDir");
    body.extend_from_slice(&[0xc4, 0x10]);
    body.extend_from_slice(uuid::Uuid::parse_str(dir).unwrap().as_bytes());
    body.extend_from_slice(&[0xa2]);
    body.extend_from_slice(b"ID");
    body.extend_from_slice(&[0xa1, b'x']);
    let mut entries = super::support::pieces(record);
    entries[place].1 = body;
    super::support::file(3, 3, &entries)
}
