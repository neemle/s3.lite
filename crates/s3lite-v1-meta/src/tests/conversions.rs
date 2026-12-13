use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, Parts, Version, VersionId};

use super::support::{TIME, codec, file, internal, object, pieces, wrap};

const AFFECTED: u64 = 1_710_000_000;
const SMALL: i64 = 8 * 1024 * 1024;

fn record(version: Version, stamp: u64, metadata_version: u8) -> Vec<u8> {
    let mut journal = s3lite_stored_model::Journal::default();
    journal.versions.push(codec().seal(version, stamp).unwrap());
    let current = codec().encode(&journal).unwrap();
    file(3, metadata_version, &pieces(&current))
}

fn compressed(client_sizes: [i64; 2]) -> Version {
    let mut built = object(1, TIME);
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
