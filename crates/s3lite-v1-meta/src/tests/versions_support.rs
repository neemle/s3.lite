//! The server's own answers to the questions of a listing, kept as they were written before the port answered them:
//! the lister of a metadata buffer, the lister of a loaded record and the decisions of an entry of a listing.
use std::panic::{AssertUnwindSafe, catch_unwind};

use s3lite_ports::ports::metadata::{MetadataFormat, VersionsFailure};
use s3lite_types::cmd::{
    FileInfo, FileInfoVersions, StorageError, XlMetaV2, get_all_file_info_versions, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format,
};

use crate::drive_format;
use s3lite_types::cmd::XlMetaSettings;

/// The codec the callers without a drive use: the default profile, as the server read before the port.
fn drive() -> crate::V1MetadataFormat {
    drive_format(XlMetaSettings::default())
}

/// An answer as a value, or the words of its error and whether the server's own error type stands behind them.
pub type Shown = Result<serde_json::Value, (String, bool)>;

fn words(error: &anyhow::Error) -> (String, bool) {
    (error.to_string(), error.is::<StorageError>())
}

pub fn shown(answer: anyhow::Result<FileInfoVersions>) -> Shown {
    answer
        .map(|found| serde_json::to_value(found).unwrap())
        .map_err(|error| words(&error))
}

/// The versions of a loaded record, with the phase that failed; a panic of the lister is a corrupt file.
fn server_loaded(record: &[u8], all_parts: bool) -> Loaded {
    let mut xl = XlMetaV2::default();
    xl.load_or_convert(record).map_err(|error| ("load", error))?;
    let listed = catch_unwind(AssertUnwindSafe(|| xl.list_versions("photos", "obj", all_parts)));
    let listed = listed.unwrap_or_else(|_| Err(StorageError::FileCorrupt.into()));
    listed.map_err(|error| ("list", error))
}

type Loaded = Result<Vec<FileInfo>, (&'static str, anyhow::Error)>;

fn phased(answer: Loaded) -> Shown {
    let found = answer.map(|found| serde_json::to_value(found).unwrap());
    found.map_err(|(phase, error)| (format!("{phase}: {error}"), error.is::<StorageError>()))
}

fn port_loaded(record: &[u8], all_parts: bool) -> Loaded {
    let listed = drive().list_versions(record, "photos", "obj", all_parts);
    listed.map_err(|failure| match failure {
        VersionsFailure::Load(error) => ("load", error),
        VersionsFailure::List(error) => ("list", error),
    })
}

/// Whether the server's latest version of an entry is a delete marker, as an entry decided it before the port.
fn server_latest(record: &[u8]) -> bool {
    if !is_xl2_v1_format(record) {
        return false;
    }
    match is_indexed_meta_v2(record) {
        Ok((Some(meta), _)) => return meta.is_latest_delete_marker(),
        Err(_) => return true,
        _ => {}
    }
    let mut xl = XlMetaV2::default();
    xl.load_or_convert(record).map_or(true, |()| xl.is_latest_delete_marker())
}

fn server_all_free(record: &[u8]) -> bool {
    if !is_xl2_v1_format(record) {
        return false;
    }
    match is_indexed_meta_v2(record) {
        Ok((Some(meta), _)) => return meta.all_hidden(false),
        Err(_) => return true,
        _ => {}
    }
    let mut xl = XlMetaV2::default();
    let loaded = xl.load_or_convert(record);
    loaded.map_or(true, |()| xl.versions.iter().all(|version| version.header.free_version()))
}

fn server_shows(record: &[u8]) -> bool {
    matches!(is_indexed_meta_v2(record), Ok((Some(versions), _)) if !versions.all_hidden(true))
}

/// What the server and the port answer to every question of a listing about one record; the answers of the server.
fn listing(record: &[u8], case: &str) -> Shown {
    let format = drive();
    for all_parts in [true, false] {
        let server = shown(get_all_file_info_versions(record, "photos", "obj", all_parts));
        let found = shown(format.all_versions(record, "photos", "obj", all_parts));
        assert_eq!(found, server, "{case}: all versions, parts {all_parts}");
        let server = phased(server_loaded(record, all_parts));
        let found = phased(port_loaded(record, all_parts));
        assert_eq!(found, server, "{case}: loaded versions, parts {all_parts}");
    }
    for free in [false, true] {
        let server = shown(get_file_info_versions(record, "photos", "obj", free));
        let found = shown(format.file_info_versions(record, "photos", "obj", free));
        assert_eq!(found, server, "{case}: versions, free {free}");
    }
    assert_eq!(format.latest_is_delete_marker(record), server_latest(record), "{case}: latest marker");
    assert_eq!(format.all_free_versions(record), server_all_free(record), "{case}: all free");
    assert_eq!(format.shows_in_listing(record), server_shows(record), "{case}: shows");
    shown(get_all_file_info_versions(record, "photos", "obj", true))
}

/// Every question of a listing about one record, asked of the server and of the port.
pub fn compare_listing(record: &[u8], case: &str) {
    let _ = listing(record, case);
}

/// The same, for a record that the server lists without failing.
pub fn compare_listed(record: &[u8], case: &str) {
    let server = listing(record, case);
    assert!(server.is_ok(), "{case}: the server refuses what is meant to be read: {server:?}");
}
