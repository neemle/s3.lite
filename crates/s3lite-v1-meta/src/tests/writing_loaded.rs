//! What the server's loader takes, the codec takes, and it writes to it as the server does: a record is never started
//! again because the codec reads less than the server.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Version, VersionId};
use s3lite_types::cmd::{XlMetaSettings, XlMetaV2};

use super::support::{Pieces, container, file, pieces};
use super::writing_support::{
    FIRST, SECOND, THIRD, add_alike, info, marker_info, same_add, settings, update_alike,
};
use crate::drive_format;

fn open() -> XlMetaSettings {
    settings(MetaPrefix::S3lite, i64::MAX)
}

/// An object and a delete marker the server wrote.
fn record() -> Vec<u8> {
    let first = same_add(open(), &[], &info(FIRST, 100), "object");
    same_add(open(), &first, &marker_info(SECOND, 200), "marker")
}

fn block_of(entries: &Pieces) -> Vec<u8> {
    let head = vec![3, 3, entries.len() as u8];
    entries.iter().fold(head, |block, (header, body)| {
        s3lite_msgp::append_bytes(s3lite_msgp::append_bytes(block, header), body)
    })
}

fn server_loads(record: &[u8]) -> bool {
    XlMetaV2::with_settings(open()).load(record).is_ok()
}

fn codec_loads(record: &[u8]) -> bool {
    drive_format(open()).decode(record).is_ok()
}

fn flagged(bits: u8) -> Vec<u8> {
    let mut entries = pieces(&record());
    for (header, _) in &mut entries {
        let at = header.len() - 3;
        header[at] |= bits;
    }
    file(3, 3, &entries)
}

fn followed_by(extra: &[u8]) -> Vec<u8> {
    let mut block = block_of(&pieces(&record()));
    block.extend_from_slice(extra);
    container(&block, &[])
}

fn declaring_fewer() -> Vec<u8> {
    let mut block = block_of(&pieces(&record()));
    block[2] = 1;
    container(&block, &[])
}

fn of_unknown_kind() -> Vec<u8> {
    let mut entries = pieces(&record());
    let header = &mut entries[0].0;
    let at = header.len() - 4;
    header[at] = 9;
    file(3, 3, &entries)
}

#[test]
fn a_record_the_server_takes_is_added_to_and_updated_as_the_server_does() {
    let cases = [
        ("unknown flag bits", flagged(0x08)),
        ("flag bits up to the sign", flagged(0x70)),
        ("every unknown flag bit below the sign", flagged(0x78)),
        ("bytes after the versions", followed_by(&[0xc3, 1, 2, 3])),
        ("a smaller count of versions", declaring_fewer()),
    ];
    for (case, stored) in cases {
        assert!(server_loads(&stored), "{case}: the server takes it");
        assert!(codec_loads(&stored), "{case}: the codec takes it");
        add_alike(open(), &stored, &info(THIRD, 150), case);
        add_alike(open(), &stored, &marker_info(THIRD, 300), case);
        update_alike(open(), &stored, &info(FIRST, 300), case);
    }
}

#[test]
fn flag_bits_nobody_knows_are_kept_when_the_record_is_written_again() {
    let stored = flagged(0x48);
    let format = drive_format(open());
    let journal = format.decode(&stored).unwrap();
    assert!(journal.versions.iter().all(|entry| entry.flags.unknown == 0x48));
    assert_eq!(format.encode(&journal).unwrap(), stored);
}

#[test]
fn a_record_the_codec_cannot_represent_is_refused_and_never_started_again() {
    let stored = of_unknown_kind();
    assert!(server_loads(&stored), "the server takes it");
    assert!(!codec_loads(&stored), "the codec does not");
    let format = drive_format(open());
    assert!(format.with_version(&stored, &info(THIRD, 150)).is_err());
    assert!(format.with_updated_metadata(&stored, &info(FIRST, 300)).is_err());
}

/// The record with the header of the entry at `at` naming the version `named` and the body keeping its own.
fn renamed(at: usize, named: &str) -> Vec<u8> {
    let first = same_add(open(), &[], &info(FIRST, 200), "object");
    let mut entries = pieces(&same_add(open(), &first, &info(THIRD, 100), "object"));
    entries[at].0[3..19].copy_from_slice(uuid::Uuid::parse_str(named).unwrap().as_bytes());
    file(3, 3, &entries)
}

#[test]
fn the_version_the_header_names_is_the_one_that_is_updated() {
    // a header of the first entry that names the second, and a body that names the first
    let stored = renamed(0, THIRD);
    assert!(server_loads(&stored) && codec_loads(&stored));
    update_alike(open(), &stored, &info(THIRD, 300), "the first of two that name the same version");
    update_alike(open(), &stored, &info(THIRD, 0), "without a new time");
    update_alike(open(), &stored, &info(FIRST, 300), "a version only a body names");
    // a header that names a version no other entry has
    let alone = renamed(0, SECOND);
    update_alike(open(), &alone, &info(SECOND, 300), "a header that no body names");
    let format = drive_format(open());
    let journal: Journal = format.decode(&stored).unwrap();
    assert_eq!(journal.versions[0].listed.id, VersionId(*uuid::Uuid::parse_str(THIRD).unwrap().as_bytes()));
}

#[test]
fn inline_data_is_kept_under_the_id_as_it_was_written() {
    let lower = "abcdefab-abcd-4abc-8abc-abcdefabcdef";
    let upper = lower.to_uppercase();
    for id in [upper.as_str(), lower, "", "null", FIRST] {
        let mut stored = info(id, 100);
        stored.data = Some(vec![1, 2, 3]);
        stored.size = 3;
        stored.parts[0].size = 3;
        stored.parts[0].actual_size = 3;
        let first = same_add(open(), &[], &stored, id);
        let mut again = stored.clone();
        again.data = Some(vec![9]);
        same_add(open(), &first, &again, id);
        let mut other = info(SECOND, 90);
        other.data = Some(vec![7]);
        other.size = 1;
        let both = same_add(open(), &first, &other, id);
        same_add(open(), &both, &stored, id);
    }
}

#[test]
fn text_that_stands_for_bytes_is_written_as_the_bytes_and_found_again() {
    let escaped = s3lite_msgp::wire_string_from_bytes(&[0xff, b'x', 0xfe]);
    assert!(escaped.len() > 3, "the text carries escapes");
    let key = format!("x-amz-meta-{escaped}");
    let internal = format!("x-s3lite-internal-{escaped}");
    let mut stored = info(FIRST, 100);
    stored.metadata.insert(key.clone(), escaped.clone());
    stored.metadata.insert(internal.clone(), escaped.clone());
    let first = same_add(open(), &[], &stored, "written");
    let mut changed = info(FIRST, 100);
    changed.metadata.insert(key, format!("{escaped}!"));
    changed.metadata.insert(internal, format!("{escaped}!"));
    let second = super::writing_support::same_update(open(), &first, &changed, "updated");
    let journal = drive_format(open()).decode(&second).unwrap();
    let kept = |entries: &Option<Vec<(Vec<u8>, Vec<u8>)>>| entries.as_ref().map_or(0, Vec::len);
    let Version::Object(object) = &journal.versions[0].version else {
        panic!("an object")
    };
    assert_eq!((kept(&object.user), kept(&object.system)), (2, 1), "no entry is there twice");
    let mut marker = marker_info(SECOND, 200);
    marker.metadata.insert(format!("x-s3lite-internal-{escaped}"), "v".to_string());
    same_add(open(), &second, &marker, "marker");
}
