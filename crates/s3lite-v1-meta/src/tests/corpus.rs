use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Version, VersionEntry};

use super::support::{codec, from_hex, writing};

fn read_back(record: &[u8], entry: VersionEntry) -> Version {
    let written = Journal {
        versions: vec![entry],
        ..Journal::default()
    };
    let bytes = writing(record).encode(&written).unwrap();
    codec().decode(&bytes).unwrap().versions.remove(0).version
}

fn round_trip(text: &str) -> Journal {
    let record = from_hex(text);
    let journal = codec().decode(&record).unwrap();
    assert_eq!(codec().encode(&journal).unwrap(), record, "written back byte for byte");
    for entry in &journal.versions {
        let resealed = writing(&record)
            .seal(entry.version.clone(), entry.writer_stamp)
            .unwrap();
        assert_eq!(
            resealed.fingerprint,
            entry.fingerprint,
            "fingerprint of {:?}",
            entry.version.id()
        );
        assert_eq!(resealed.flags, entry.flags, "flags of {:?}", entry.version.id());
        assert_eq!(read_back(&record, resealed.clone()), entry.version);
        assert_eq!(resealed.shards, entry.shards);
    }
    journal
}

macro_rules! stored {
    ($name:ident, $file:literal, $versions:literal) => {
        #[test]
        fn $name() {
            let journal = round_trip(include_str!($file));
            assert_eq!(journal.versions.len(), $versions);
        }
    };
}

stored!(multipart, "../../tests/fixtures/multipart.hex", 1);
stored!(zero_length, "../../tests/fixtures/zero_length.hex", 1);
stored!(non_utf8_metadata, "../../tests/fixtures/non_utf8_metadata.hex", 1);
stored!(part_files, "../../tests/fixtures/part_files.hex", 1);
stored!(encrypted_inline, "../../tests/fixtures/encrypted_inline.hex", 1);
stored!(unfinished_upload, "../../tests/fixtures/unfinished_upload.hex", 1);

#[test]
fn versions_with_a_delete_marker() {
    let journal = round_trip(include_str!("../../tests/fixtures/versions_with_delete_marker.hex"));
    assert!(
        journal
            .versions
            .iter()
            .any(|entry| matches!(entry.version, Version::DeleteMarker(_)))
    );
}

#[test]
fn null_and_versioned_entries() {
    let journal = round_trip(include_str!("../../tests/fixtures/null_and_versioned.hex"));
    assert!(journal.versions.len() > 1);
}

#[test]
fn compatibility_vectors_of_both_naming_sets() {
    for text in [
        include_str!("../../../../tests/fixtures/vendor_compat_bytes/xlmeta_default_prefix.hex"),
        include_str!("../../../../tests/fixtures/vendor_compat_bytes/xlmeta_compat_prefix.hex"),
    ] {
        let journal = round_trip(text);
        assert_eq!(journal.versions.len(), 1);
    }
}

stored!(marker_only, "../../tests/fixtures/marker_only.hex", 1);
stored!(inline_null_version, "../../tests/fixtures/inline_null_version.hex", 1);
stored!(inline_single, "../../tests/fixtures/inline_single.hex", 1);
stored!(three_versions, "../../tests/fixtures/three_versions.hex", 3);
stored!(after_a_removal, "../../tests/fixtures/after_a_removal.hex", 1);
