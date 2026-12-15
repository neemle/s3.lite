use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirId, DataDirectory, Journal, MetadataError, Version, VersionId};

use super::support::{TIME, codec, internal, journal, marker, object, sealed, wrap};
use s3lite_v1_meta::{V1MetadataFormat, V1Naming};

fn ids(built: &Journal) -> Vec<u8> {
    built.versions.iter().map(|entry| entry.version.id().0[0]).collect()
}

#[test]
fn a_new_version_goes_before_the_first_that_is_not_newer() {
    let mut built = Journal::default();
    for (id, time) in [(1, TIME), (2, TIME + 2), (3, TIME + 1), (4, TIME + 1), (5, TIME - 1)] {
        codec().add(&mut built, sealed(wrap(object(id, time)))).unwrap();
    }
    assert_eq!(ids(&built), vec![2, 4, 3, 1, 5]);
}

#[test]
fn a_version_with_a_known_id_replaces_it() {
    let mut built = journal(vec![wrap(object(2, TIME + 1)), wrap(object(1, TIME))]);
    codec().add(&mut built, sealed(marker(1, TIME + 5))).unwrap();
    assert_eq!(ids(&built), vec![1, 2]);
    assert!(matches!(built.versions[0].version, Version::DeleteMarker(_)));
}

#[test]
fn the_limit_rejects_additions_but_not_replacements() {
    let limited = V1MetadataFormat::new(
        V1Naming::new(super::support::PREFIX, Vec::new()),
        1,
        super::support::now,
    );
    let mut built = journal(vec![wrap(object(1, TIME))]);
    let refused = limited.add(&mut built, sealed(wrap(object(2, TIME))));
    assert_eq!(refused, Err(MetadataError::TooManyVersions));
    limited.add(&mut built, sealed(wrap(object(1, TIME + 1)))).unwrap();
    assert_eq!(built.versions.len(), 1);
}

#[test]
fn removal_frees_a_data_directory_that_nothing_else_uses() {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    codec().set_inline_shard(&mut built, VersionId([1; 16]), b"x".to_vec());
    assert_eq!(codec().remove(&mut built, VersionId([9; 16])), Ok(None));
    let removed = codec().remove(&mut built, VersionId([1; 16])).unwrap().unwrap();
    assert_eq!(
        removed.unreferenced_data_dir,
        Some(DataDirectory::Id(DataDirId([101; 16])))
    );
    assert!(built.versions.is_empty() && built.inline.is_empty());
}

#[test]
fn a_shared_data_directory_stays() {
    let mut copy = object(2, TIME + 1);
    copy.data_dir = DataDirId([101; 16]);
    let mut built = journal(vec![wrap(copy), wrap(object(1, TIME)), marker(3, TIME - 1)]);
    let removed = codec().remove(&mut built, VersionId([1; 16])).unwrap().unwrap();
    assert_eq!(removed.unreferenced_data_dir, None);
    let removed = codec().remove(&mut built, VersionId([3; 16])).unwrap().unwrap();
    assert_eq!(removed.unreferenced_data_dir, None);
}

#[test]
fn a_transitioned_version_leaves_a_free_version() {
    let mut moved = object(1, TIME);
    moved.system = Some(vec![
        internal("transition-status", "complete"),
        internal("transition-tier", "COLD"),
        internal("transitioned-object", "a/b"),
        internal("transitioned-versionID", ""),
        internal("actual-size", "3"),
    ]);
    let free = codec()
        .remember_remote(&wrap(moved), VersionId([7; 16]), 7)
        .unwrap()
        .unwrap();
    assert!(free.flags.free_version && !free.flags.data_on_drive);
    assert_eq!(
        (free.version.id(), free.version.modified_ns()),
        (VersionId([7; 16]), TIME)
    );
    let names: Vec<_> = free.version.system().iter().map(|(key, _)| key.clone()).collect();
    let expected = [
        "free-version",
        "transition-tier",
        "transitioned-object",
        "transitioned-versionID",
    ];
    assert_eq!(names, expected.map(|name| internal(name, "").0));
}

#[test]
fn other_versions_leave_nothing_behind() {
    let free = VersionId([7; 16]);
    assert_eq!(codec().remember_remote(&wrap(object(1, TIME)), free, 7).unwrap(), None);
    assert_eq!(codec().remember_remote(&marker(1, TIME), free, 7).unwrap(), None);
}

#[test]
fn replacing_data_drops_its_inline_shard_and_a_metadata_update_keeps_it() {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    codec().set_inline_shard(&mut built, VersionId([1; 16]), b"x".to_vec());
    codec().add(&mut built, sealed(wrap(object(1, TIME)))).unwrap();
    assert_eq!(built.inline.len(), 1);
    let mut rewritten = object(1, TIME + 1);
    rewritten.data_dir = DataDirId([8; 16]);
    codec().add(&mut built, sealed(wrap(rewritten))).unwrap();
    assert!(built.inline.is_empty());
}

#[test]
fn a_transition_still_under_way_is_not_remembered() {
    let mut pending = object(1, TIME);
    pending.system = Some(vec![internal("transition-status", "pending")]);
    let remembered = codec().remember_remote(&wrap(pending), VersionId([7; 16]), 7).unwrap();
    assert_eq!(remembered, None);
}
