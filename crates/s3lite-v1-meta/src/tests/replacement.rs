use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, Version, VersionId};

use super::support::{PREFIX, TIME, codec, file, journal, marker, object, pair, pieces, sealed, unreadable, wrap};
use crate::V1Naming;
use crate::rules::rename;
use crate::rules::seal::Sealer;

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
    assert!(matches!(
        unreadable(&read.versions[0].version),
        Some(MetadataError::Refused(_))
    ));
    assert_eq!(unreadable(&read.versions[1].version), None);
    assert_eq!(read.versions[0].version.id(), VersionId([2; 16]));
    assert_eq!(codec().encode(&read).unwrap(), record);
    assert!(codec().seal(read.versions[0].version.clone(), 0).is_err());
}

#[test]
fn a_healthy_version_is_removed_beside_a_damaged_one() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    let removed = codec().remove(&mut read, VersionId([1; 16])).unwrap().unwrap();
    assert!(removed.unreferenced_data_dir.is_some());
    assert!(codec().remove(&mut read, VersionId([3; 16])).unwrap().is_some());
    assert_eq!(ids(&read), vec![2]);
}

#[test]
fn removing_the_damaged_version_fails_and_changes_nothing() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    let before = read.clone();
    let refused = codec().remove(&mut read, VersionId([2; 16]));
    assert!(matches!(refused, Err(MetadataError::Refused(_))));
    assert_eq!(read, before);
}

#[test]
fn a_damaged_version_can_be_overwritten() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    codec().add(&mut read, sealed(wrap(object(2, TIME + 1)))).unwrap();
    assert_eq!(unreadable(&read.versions[0].version), None);
}

#[test]
fn an_unreadable_version_has_no_signature() {
    let mut read = codec().decode(&with_damaged_newest()).unwrap();
    let version = read.versions.remove(0).version;
    let naming = V1Naming::new(PREFIX, Vec::new());
    let entry = Sealer {
        naming: &naming,
        now_ns: 0,
    }
    .stamped(version, 0);
    assert_eq!((entry.fingerprint, entry.flags.data_on_drive), (*b"err\0", false));
}

#[test]
fn a_changed_stamp_rewrites_a_carried_body() {
    let mut entries = pieces(&codec().encode(&journal(vec![wrap(object(1, TIME))])).unwrap());
    entries[0].1[0] += 1;
    entries[0].1.extend_from_slice(b"\xa2zz\x01");
    let mut read = codec().decode(&file(3, 3, &entries)).unwrap();
    assert!(read.versions[0].carried.is_some());
    read.versions[0].writer_stamp = 9;
    let written = codec().decode(&codec().encode(&read).unwrap()).unwrap();
    assert_eq!(
        (written.versions[0].writer_stamp, written.versions[0].carried.clone()),
        (9, None)
    );
}

#[test]
fn a_changed_version_rewrites_a_carried_body() {
    let mut entries = pieces(&codec().encode(&journal(vec![marker(1, TIME)])).unwrap());
    entries[0].1[0] += 1;
    entries[0].1.extend_from_slice(b"\xa2zz\x01");
    let mut read = codec().decode(&file(3, 3, &entries)).unwrap();
    let Version::DeleteMarker(found) = &mut read.versions[0].version else {
        panic!("marker")
    };
    found.system = Some(vec![pair("note", "new")]);
    let written = codec().decode(&codec().encode(&read).unwrap()).unwrap();
    assert_eq!(
        (
            written.versions[0].version.system().len(),
            written.versions[0].carried.clone()
        ),
        (1, None)
    );
}

#[test]
fn an_unreadable_version_keeps_its_keys() {
    let version = codec()
        .decode(&with_damaged_newest())
        .unwrap()
        .versions
        .remove(0)
        .version;
    let mut renamed = version.clone();
    rename::decoded(&V1Naming::new(PREFIX, Vec::new()), &mut renamed);
    assert_eq!(renamed, version);
}
