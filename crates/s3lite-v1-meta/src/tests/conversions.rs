use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, Parts, Version, VersionId};

use super::support::{TIME, codec, file, internal, object, pair, pieces, wrap};

const AFFECTED: u64 = 1_710_000_000;
const SMALL: i64 = 8 * 1024 * 1024;
const S2: &str = "klauspost/compress/s2";

pub(super) fn record(version: Version, stamp: u64, metadata_version: u8) -> Vec<u8> {
    let mut journal = s3lite_stored_model::Journal::default();
    journal.versions.push(codec().seal(version, stamp).unwrap());
    let current = codec().encode(&journal).unwrap();
    file(3, metadata_version, &pieces(&current))
}

fn compression(value: &str) -> (Vec<u8>, Vec<u8>) {
    pair("X-S3lite-Internal-compression", value)
}

fn compressed(client_sizes: [i64; 2]) -> Version {
    let mut built = object(1, TIME);
    built.system = Some(vec![compression(S2)]);
    built.parts = Parts {
        numbers: vec![1, 2],
        etags: None,
        stored_sizes: vec![10, 10],
        client_sizes: Some(client_sizes.to_vec()),
        indexes: Some(vec![vec![1], vec![2]]),
    };
    wrap(built)
}

fn indexes(version: &[u8]) -> Option<Vec<Vec<u8>>> {
    let read = codec().decode(version).unwrap();
    let Version::Object(object) = &read.versions[0].version else {
        panic!("object")
    };
    object.parts.indexes.clone()
}

#[test]
fn indexes_of_small_parts_of_the_affected_builds_are_discarded() {
    let mixed = record(compressed([SMALL, SMALL + 1]), AFFECTED, 2);
    assert_eq!(indexes(&mixed), Some(vec![Vec::new(), vec![2]]));
    assert_eq!(indexes(&record(compressed([1, SMALL]), AFFECTED, 2)), None);
}

#[test]
fn other_builds_and_later_metadata_keep_their_indexes() {
    let kept = Some(vec![vec![1], vec![2]]);
    for stamp in [1_701_471_618, 1_730_156_418] {
        assert_eq!(indexes(&record(compressed([1, 1]), stamp, 2)), kept, "{stamp}");
    }
    assert_eq!(indexes(&record(compressed([1, 1]), AFFECTED, 3)), kept);
}

fn stamped(value: &str, metadata_version: u8) -> Vec<(Vec<u8>, Vec<u8>)> {
    let system = vec![
        internal("replica-timestamp", value),
        internal("replication-timestamp", value),
    ];
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(system),
    };
    let stored = record(Version::DeleteMarker(marker), 7, metadata_version);
    codec().decode(&stored).unwrap().versions[0].version.system().to_vec()
}

#[test]
fn replication_times_of_old_markers_become_utc() {
    let converted = stamped("2023-01-02T03:04:05.500+02:00", 1);
    let expected = "2023-01-02T01:04:05.5Z";
    assert_eq!(
        converted,
        vec![
            internal("replica-timestamp", expected),
            internal("replication-timestamp", expected)
        ]
    );
}

#[test]
fn other_values_and_later_metadata_stay() {
    for (value, metadata_version) in [("yesterday", 1), ("2023-01-02T03:04:05+02:00", 2)] {
        assert_eq!(
            stamped(value, metadata_version)[0],
            internal("replica-timestamp", value)
        );
    }
}

#[test]
fn a_time_that_is_not_text_stays() {
    let value = (internal("replica-timestamp", "").0, vec![0xff, 0xfe]);
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(vec![value.clone()]),
    };
    let stored = record(Version::DeleteMarker(marker), 7, 1);
    assert_eq!(codec().decode(&stored).unwrap().versions[0].version.system(), [value]);
}

#[test]
fn a_small_part_without_an_index_changes_nothing() {
    let mut built = object(1, TIME);
    built.system = Some(vec![compression(S2)]);
    built.parts.client_sizes = Some(vec![1]);
    built.parts.stored_sizes = vec![1];
    built.parts.indexes = Some(vec![Vec::new()]);
    let stored = record(wrap(built), AFFECTED, 2);
    assert_eq!(indexes(&stored), Some(vec![Vec::new()]));
}

#[test]
fn entries_of_an_older_container_are_converted_too() {
    let system = vec![internal("replica-timestamp", "2023-01-02T03:04:05+02:00")];
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(system),
    };
    let body = pieces(&record(Version::DeleteMarker(marker), 7, 3)).remove(0).1;
    let older = [&b"XL2 1   \x81\xa8Versions\x91"[..], &body].concat();
    let read = codec().decode(&older).unwrap();
    assert_eq!(
        read.versions[0].version.system()[0],
        internal("replica-timestamp", "2023-01-02T01:04:05Z")
    );
}

#[test]
fn parts_of_another_compression_keep_their_indexes() {
    for scheme in [None, Some("golang/snappy/LZ77")] {
        let Version::Object(mut built) = compressed([1, 1]) else {
            panic!("object")
        };
        built.system = scheme.map(|value| vec![compression(value)]);
        let stored = record(Version::Object(built), AFFECTED, 2);
        assert_eq!(indexes(&stored), Some(vec![vec![1], vec![2]]), "{scheme:?}");
    }
}

fn first_form(version: Version) -> Vec<u8> {
    let body = pieces(&record(version, AFFECTED, 3)).remove(0).1;
    [&b"XL2 1   \x81\xa8Versions\x91"[..], &body].concat()
}

#[test]
fn an_older_container_keeps_the_indexes() {
    assert_eq!(indexes(&first_form(compressed([1, 1]))), Some(vec![vec![1], vec![2]]));
}

#[test]
fn a_later_write_of_an_older_container_carries_the_stored_time() {
    let text = "2023-01-02T03:04:05+02:00";
    let system = vec![internal("replica-timestamp", text)];
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(system),
    };
    let read = codec().decode(&first_form(Version::DeleteMarker(marker))).unwrap();
    let written = codec().encode(&read).unwrap();
    assert!(written.windows(text.len()).any(|window| window == text.as_bytes()));
    let again = codec().decode(&written).unwrap();
    assert_eq!(again.versions[0].fingerprint, read.versions[0].fingerprint);
    assert_eq!(
        again.versions[0].version.system(),
        [internal("replica-timestamp", text)]
    );
}

#[test]
fn old_time_stamps_follow_the_stated_grammar() {
    for (from, to) in [
        ("2023-01-02t03:04:05z", "2023-01-02T03:04:05Z"),
        ("2023-01-02 03:04:05+01:00", "2023-01-02T02:04:05Z"),
        ("2023-01-02T03:04:05.123456789999Z", "2023-01-02T03:04:05.123456789Z"),
        ("2023-01-02T03:04:05.000Z", "2023-01-02T03:04:05Z"),
        ("2016-12-31T23:59:60Z", "2016-12-31T23:59:60.1Z"),
        ("2023-01-02T03:04:05+0200", "2023-01-02T03:04:05+0200"),
        ("2023-01-02T03:04:05+24:00", "2023-01-02T03:04:05+24:00"),
        (" 2023-01-02T03:04:05Z", " 2023-01-02T03:04:05Z"),
        ("2023-01-02T03:04:05Z ", "2023-01-02T03:04:05Z "),
        ("2023-01-02T03:04Z", "2023-01-02T03:04Z"),
    ] {
        assert_eq!(stamped(from, 1)[0], internal("replica-timestamp", to), "{from}");
    }
}

#[test]
fn the_marker_of_the_compression_must_be_in_the_capitalised_spelling() {
    let Version::Object(mut built) = compressed([1, 1]) else {
        panic!("object")
    };
    built.system = Some(vec![internal("compression", S2)]);
    let stored = record(Version::Object(built), AFFECTED, 2);
    assert_eq!(indexes(&stored), Some(vec![vec![1], vec![2]]));
}

#[test]
fn a_marker_with_a_time_in_utc_already_is_encoded_again() {
    let system = vec![internal("replica-timestamp", "2023-01-02T03:04:05Z")];
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(system),
    };
    let mut entries = pieces(&record(Version::DeleteMarker(marker), 7, 3));
    let at = entries[0]
        .0
        .windows(5)
        .position(|window| window[0] == 0xc4 && window[1] == 4)
        .unwrap()
        + 2;
    entries[0].0[at] ^= 0xff;
    let old = file(3, 1, &entries);
    assert_ne!(codec().encode(&codec().decode(&old).unwrap()).unwrap(), old);
}
