//! What the fourth and the fifth review of the deletes and the renames found: whether a version can reach a shard is told by
//! one function for the delete and the rename; a rename that would replace a shard another version can reach is refused, and
//! no shard is ever copied; a version is never listed under an id another version has. Where the server loses data or writes
//! ids twice the test is codec only and states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Version, VersionEntry};

use super::deleting::{OTHER_DIR, apart, inline};
use super::deleting_review::{id_of, untimed};
use super::deleting_support::{record_of, removal, removal_of_tiered, tiered};
use super::renamed::FREE;
use super::writing_support::{DIR, FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::drive_format;

fn keys(journal: &Journal) -> Vec<Vec<u8>> {
    journal.inline.iter().map(|item| item.key.clone()).collect()
}

fn stays(keys: &[Vec<u8>], id: &str) -> bool {
    keys.iter().any(|key| key == id.as_bytes())
}

/// The record of the version `first`, listed under THIRD and holding the body of the id it had, and of another version that
/// is listed under the id of that body.
fn listed_under_the_id_of_a_body(first: s3lite_types::cmd::FileInfo) -> (crate::V1MetadataFormat, Vec<u8>) {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let id = id_of(&first.version_id);
    let record = record_of(setup, &[first, apart(OTHER_DIR, 300)]);
    let mut journal = format.decode(&record).unwrap();
    for entry in &mut journal.versions {
        if entry.listed.id == id {
            entry.listed.id = id_of(THIRD);
        } else if entry.listed.id == id_of(OTHER_DIR) {
            entry.listed.id = id;
        }
    }
    let record = format.encode(&journal).unwrap();
    (format, record)
}

#[test]
fn a_replacement_is_refused_where_a_version_reads_the_shard_by_the_id_of_its_body() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    // the version of the body SECOND is listed under THIRD, and the version of the body FIRST is one that reads its shard
    let reader = journal.versions.iter_mut().find(|entry| entry.listed.id == id_of(SECOND)).unwrap();
    if let Version::Object(object) = &mut reader.version {
        object.id = id_of(FIRST);
    }
    reader.listed.id = id_of(THIRD);
    let record = format.encode(&journal).unwrap();
    assert!(format.with_renamed_version(&record, &inline(FIRST, 300, 7), false).is_err());
}

#[test]
fn a_replacement_that_no_version_reads_goes_with_its_shard_and_makes_no_other_key() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let disk = format.with_renamed_version(&record, &info(FIRST, 300), false).unwrap();
    assert!(keys(&format.decode(&disk.record).unwrap()).is_empty(), "the stale shard is gone");
    let renamed = format.with_renamed_version(&record, &inline(FIRST, 300, 7), false).unwrap();
    assert_eq!(keys(&format.decode(&renamed.record).unwrap()), vec![FIRST.as_bytes().to_vec()]);
    // a version that is new has nothing under its key to protect
    let added = format.with_renamed_version(&record, &inline(THIRD, 400, 5), false).unwrap();
    assert_eq!(format.decode(&added.record).unwrap().inline.len(), 2);
}

#[test]
fn a_shard_under_the_id_of_the_body_of_a_version_that_goes_stays_where_another_version_is_listed_under_that_id() {
    let (format, record) = listed_under_the_id_of_a_body(info(SECOND, 100));
    let mut journal = format.decode(&record).unwrap();
    format.set_inline_shard(&mut journal, id_of(SECOND), vec![3; 3]);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(THIRD)], false).unwrap();
    let after = format.decode(&deleted.record.unwrap()).unwrap();
    assert_eq!(format.inline_shard(&after, id_of(SECOND)), Some(&[3; 3][..]));
}

#[test]
fn the_shard_under_the_id_of_a_body_goes_with_the_version_when_nothing_reads_it() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[apart(SECOND, 100), apart(OTHER_DIR, 200)]);
    let mut journal = format.decode(&record).unwrap();
    journal.versions.iter_mut().filter(|entry| entry.listed.id == id_of(SECOND)).for_each(|entry| entry.listed.id = id_of(THIRD));
    format.set_inline_shard(&mut journal, id_of(SECOND), vec![3; 3]);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(THIRD)], false).unwrap();
    assert!(!stays(&keys(&format.decode(&deleted.record.unwrap()).unwrap()), SECOND));
}

/// FIRST is deleted and leaves the directory DIR; SECOND is changed by `change` and has no shard of its own, and a shard is
/// kept under the text of DIR.
fn after_deleting_first(change: impl Fn(&mut VersionEntry)) -> Vec<Vec<u8>> {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 100), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    format.set_inline_shard(&mut journal, id_of(DIR), vec![5; 3]);
    journal.versions.iter_mut().filter(|entry| entry.listed.id == id_of(SECOND)).for_each(change);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(FIRST)], false).unwrap();
    keys(&format.decode(&deleted.record.unwrap()).unwrap())
}

#[test]
fn a_shard_under_the_directory_a_delete_leaves_stays_for_every_version_that_can_reach_it() {
    assert!(!stays(&after_deleting_first(|_| {}), DIR), "no version reaches it");
    assert!(stays(&after_deleting_first(|entry| entry.listed.id = id_of(DIR)), DIR), "a version listed under it");
    let by_body = |entry: &mut VersionEntry| {
        if let Version::Object(object) = &mut entry.version {
            object.id = id_of(DIR);
        }
    };
    assert!(stays(&after_deleting_first(by_body), DIR), "a version whose body has that id");
}

#[test]
fn a_shard_under_the_id_of_a_deleted_version_goes_where_the_version_that_names_it_has_a_shard_of_its_own() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    // SECOND names the directory FIRST, and has a shard of its own: it never reads the one under FIRST
    journal.versions.iter_mut().filter(|entry| entry.listed.id == id_of(SECOND)).for_each(|entry| {
        if let Version::Object(object) = &mut entry.version {
            object.data_dir = s3lite_stored_model::DataDirId(id_of(FIRST).0);
        }
    });
    format.set_inline_shard(&mut journal, id_of(SECOND), vec![2; 3]);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(FIRST)], false).unwrap();
    let after = format.decode(&deleted.record.unwrap()).unwrap();
    assert!(!stays(&keys(&after), FIRST), "SECOND never reads it");
    assert_eq!(format.inline_shard(&after, id_of(SECOND)), Some(&[2; 3][..]));
}

#[test]
fn the_marker_of_a_delete_does_not_take_the_id_of_an_object_that_moves_to_its_tier() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 100)]);
    let mut asked = removal(FIRST);
    asked.deleted = true;
    asked.mod_time = marker_info(FIRST, 300).mod_time;
    asked.transition_status = "complete".to_string();
    assert!(format.without_versions(&record, &[asked.clone()], false).is_err());
    // an object that goes is replaced by the marker
    asked.transition_status = String::new();
    let deleted = format.without_versions(&record, &[asked], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 1);
}

#[test]
fn an_object_is_not_listed_under_the_id_of_its_body_where_another_version_is() {
    // a transition to the tier lists the object under the id of its body
    let (format, record) = listed_under_the_id_of_a_body(info(SECOND, 100));
    let mut moving = removal(THIRD);
    moving.transition_status = "complete".to_string();
    assert!(format.without_versions(&record, &[moving], false).is_err());
    // so does the state of a purge
    let mut purging = removal(THIRD);
    purging.mark_deleted = true;
    assert!(format.without_versions(&record, &[purging], false).is_err());
    // and the expiry of the restored copy of a tiered object
    let (format, record) = listed_under_the_id_of_a_body(tiered(SECOND, 100));
    let mut expiring = removal(THIRD);
    expiring.expire_restored = true;
    assert!(format.without_versions(&record, &[expiring], false).is_err());
    // where nobody has the id of the body it is listed under that id, and the delete goes on
    let mut journal = format.decode(&record).unwrap();
    journal.versions.retain(|entry| entry.listed.id == id_of(THIRD));
    let alone = format.encode(&journal).unwrap();
    let mut moving = removal(THIRD);
    moving.transition_status = "complete".to_string();
    assert!(format.without_versions(&alone, &[moving], false).is_ok());
}

#[test]
fn a_tiered_object_of_no_time_whose_directory_stays_is_replaced_by_the_marker_even_with_the_id_of_the_marker_as_free_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = untimed(setup, &record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]), 1);
    let mut asked = removal_of_tiered(FIRST, FIRST);
    asked.deleted = true;
    asked.mod_time = marker_info(FIRST, 300).mod_time;
    // no free version is inserted, so no id is taken by it
    let deleted = format.without_versions(&record, &[asked.clone()], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 2);
    // where the free version is inserted its id is not the one of the marker
    let record = record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]);
    assert!(format.without_versions(&record, &[asked], false).is_err());
    let mut elsewhere = removal_of_tiered(FIRST, FREE);
    elsewhere.deleted = true;
    elsewhere.mod_time = marker_info(FIRST, 300).mod_time;
    let deleted = format.without_versions(&record, &[elsewhere], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 3);
}
