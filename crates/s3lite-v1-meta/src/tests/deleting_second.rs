//! What the second review of the deletes and the renames found: the shards that versions read through the data directory
//! or by their own id, the free versions whose id a version has, and the bodies that hold no object. Where the server loses
//! data the test states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::Version;

use super::deleting::{apart, inline, placed};
use super::deleting_review::{id_of, kept_shard};
use super::deleting_support::{record_of, removal, removal_of_tiered, tiered};
use super::renamed::{both, with};
use super::support::{file, pieces};
use super::writing_support::{FIRST, SECOND, THIRD, info, settings};
use crate::drive_format;

#[test]
fn the_shard_of_a_version_that_is_replaced_goes_when_another_version_names_its_id_only_as_a_directory() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND names the id of FIRST as its data directory but reads the shard it keeps under its own id
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(inline(SECOND, 200, 2), FIRST)]);
    both(setup, &record, &info(FIRST, 300), "FIRST written over");
    let renamed = format.with_renamed_version(&record, &info(FIRST, 300), false).unwrap();
    let journal = format.decode(&renamed.record).unwrap();
    assert_eq!(format.inline_shard(&journal, id_of(FIRST)), None, "the new FIRST reads none of the old bytes");
    assert_eq!(format.inline_shard(&journal, id_of(SECOND)), Some(&[2; 3][..]), "SECOND keeps its own");
}

#[test]
fn the_shard_of_a_version_stays_when_the_directory_a_deleted_version_leaves_is_its_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // the directory of FIRST is named as the id of SECOND, which keeps a shard of its own under that name
    let record = record_of(setup, &[placed(info(FIRST, 100), SECOND), inline(SECOND, 200, 2)]);
    let deleted = format.without_versions(&record, &[removal(FIRST)], false).unwrap();
    assert_eq!(deleted.data_dirs, vec![SECOND.to_string()]);
    assert_eq!(kept_shard(setup, &deleted.record, id_of(SECOND)), Some(vec![2; 3]));
}

#[test]
fn a_free_version_does_not_take_the_id_of_a_version() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let held = record_of(setup, &[tiered("", 100), info(SECOND, 200)]);
    assert!(format.with_renamed_version(&held, &with(removal_of_tiered("", SECOND)), false).is_err());
    let apart_held = record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]);
    assert!(format.without_versions(&apart_held, &[removal_of_tiered(FIRST, SECOND)], false).is_err());
    // an id nothing has is taken, and the object it tracks is gone
    let deleted = format.without_versions(&apart_held, &[removal_of_tiered(FIRST, THIRD)], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 2);
}

#[test]
fn a_body_of_the_type_object_that_holds_no_object_is_not_one_with_every_field_zero() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 200), info("", 100)]);
    let mut entries = pieces(&record);
    // the type and the writer, and no V2Obj
    entries[0].1 = [&b"\x82\xa4Type\x01\xa1v\x00"[..]].concat();
    let broken = file(3, 3, &entries);
    let loaded = format.decode(&broken).unwrap();
    assert!(matches!(loaded.versions[0].version, Version::Unreadable(_)));
    let mut purging = removal(FIRST);
    purging.mark_deleted = true;
    purging.replication_state.version_purge_status_internal = "PENDING".to_string();
    assert!(format.without_versions(&broken, &[purging], false).is_err());
}
