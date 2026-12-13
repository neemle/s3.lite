use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, VersionId};

use super::support::{TIME, codec, file, journal, marker, object, pair, pieces, sealed, unreadable, wrap};

fn ids(built: &Journal) -> Vec<u8> {
    built.versions.iter().map(|entry| entry.version.id().0[0]).collect()
}

#[test]
fn a_replacement_keeps_its_position_behind_a_marker_of_the_same_time() {
    let mut built = journal(vec![marker(2, TIME), wrap(object(1, TIME))]);
    let mut changed = object(1, TIME);
    changed.user = Some(vec![pair("etag", "changed")]);
    codec().add(&mut built, sealed(wrap(changed))).unwrap();
    assert_eq!(ids(&built), vec![2, 1]);
}

#[test]
fn a_replacement_with_another_time_sorts_the_whole_list() {
    let tied = vec![wrap(object(1, TIME)), marker(2, TIME), wrap(object(3, TIME - 5))];
    let mut built = journal(tied);
    codec().add(&mut built, sealed(wrap(object(3, TIME - 1)))).unwrap();
    assert_eq!(ids(&built), vec![1, 2, 3]);
    let mut built = journal(vec![marker(2, TIME), wrap(object(1, TIME)), wrap(object(3, TIME - 5))]);
    codec().add(&mut built, sealed(wrap(object(3, TIME + 1)))).unwrap();
    assert_eq!(ids(&built), vec![3, 1, 2]);
}

fn with_damaged_newest() -> Vec<u8> {
    let healthy = journal(vec![
        wrap(object(2, TIME + 1)),
        wrap(object(1, TIME)),
        marker(3, TIME - 1),
    ]);
    let mut entries = pieces(&codec().encode(&healthy).unwrap());
    entries[0].1 = vec![0xc1];
    file(3, 3, &entries)
}

#[test]
fn a_damaged_body_leaves_the_other_versions_readable_and_is_carried() {
    let record = with_damaged_newest();
    let read = codec().decode(&record).unwrap();
    assert_eq!(
        unreadable(&read.versions[0].version),
        Some(MetadataError::Corrupt("value"))
    );
    assert_eq!(unreadable(&read.versions[1].version), None);
    assert_eq!(read.versions[0].version.id(), VersionId([2; 16]));
    assert_eq!(codec().encode(&read).unwrap(), record);
    assert!(codec().seal(read.versions[0].version.clone(), 0).is_err());
}

#[test]
fn removals_that_need_the_damaged_body_fail_and_change_nothing() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    let before = read.clone();
    for id in [1, 2] {
        let refused = codec().remove(&mut read, VersionId([id; 16]));
        assert_eq!(refused, Err(MetadataError::Corrupt("value")), "version {id}");
        assert_eq!(read, before);
    }
    assert!(codec().remove(&mut read, VersionId([3; 16])).unwrap().is_some());
}

#[test]
fn a_damaged_version_can_be_overwritten() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    codec().add(&mut read, sealed(wrap(object(2, TIME + 1)))).unwrap();
    assert_eq!(unreadable(&read.versions[0].version), None);
}
