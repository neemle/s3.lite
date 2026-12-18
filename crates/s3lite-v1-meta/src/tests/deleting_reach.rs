//! What the fourth review of the deletes and the renames found: whether a version can reach a shard is told by one
//! function for the delete, the rename and the copy; a rename that would let a version read bytes of another is refused;
//! the marker of a delete takes no id a version that stays has. Where the server loses data or writes ids twice the test
//! is codec only and states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Version};

use super::deleting::{OTHER_DIR, apart, inline, placed};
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

#[test]
fn a_copy_for_a_reader_is_refused_where_another_version_reads_the_directory_the_reader_names() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND reads the shard of FIRST, and THIRD names the id of SECOND as its directory without a shard of its own: a copy
    // under the id of SECOND would be read by THIRD instead of its bytes on disk
    let held = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST), placed(info(THIRD, 300), SECOND)]);
    assert!(format.with_renamed_version(&held, &inline(FIRST, 400, 7), false).is_err());
    // with nobody else in the way it is copied, and refused nowhere else
    let free = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST), apart(THIRD, 300)]);
    let renamed = format.with_renamed_version(&free, &inline(FIRST, 400, 7), false).unwrap();
    let journal = format.decode(&renamed.record).unwrap();
    assert_eq!(format.inline_shard(&journal, id_of(SECOND)), Some(&[1; 3][..]));
    assert_eq!(format.inline_shard(&journal, id_of(FIRST)), Some(&[7; 3][..]));
}

#[test]
fn a_copy_for_a_reader_is_refused_where_another_version_is_listed_under_the_id_of_the_copy() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST), apart(OTHER_DIR, 300)]);
    let mut journal = format.decode(&record).unwrap();
    // the reader is listed under THIRD and its body has the id SECOND; another version is listed under SECOND
    for entry in &mut journal.versions {
        if entry.listed.id == id_of(SECOND) {
            entry.listed.id = id_of(THIRD);
        } else if entry.listed.id == id_of(OTHER_DIR) {
            entry.listed.id = id_of(SECOND);
        }
    }
    let record = format.encode(&journal).unwrap();
    assert!(format.with_renamed_version(&record, &inline(FIRST, 400, 7), false).is_err());
}

#[test]
fn a_copy_for_a_reader_is_refused_where_the_new_directory_is_the_id_of_the_copy() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    assert!(format.with_renamed_version(&record, &placed(inline(FIRST, 400, 7), SECOND), false).is_err());
}

#[test]
fn a_reader_listed_under_another_id_than_its_body_reads_its_bytes_by_both_and_they_go_with_it() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    let mut journal = format.decode(&record).unwrap();
    let reader = journal.versions.iter_mut().find(|entry| entry.listed.id == id_of(SECOND)).unwrap();
    reader.listed.id = id_of(THIRD);
    let record = format.encode(&journal).unwrap();
    let renamed = format.with_renamed_version(&record, &inline(FIRST, 400, 7), false).unwrap();
    let journal = format.decode(&renamed.record).unwrap();
    assert_eq!(format.inline_shard(&journal, id_of(THIRD)), Some(&[1; 3][..]), "by the id it is listed under");
    assert!(stays(&keys(&journal), SECOND), "by the id of its body");
    // the copies do not outlive the version
    let deleted = format.without_versions(&renamed.record, &[removal(THIRD)], false).unwrap();
    let after = keys(&format.decode(&deleted.record.unwrap()).unwrap());
    assert!(!stays(&after, SECOND) && !stays(&after, THIRD), "nothing is left under the ids of the version that went");
    assert!(stays(&after, FIRST), "the shard of the version that replaced FIRST stays");
}

/// FIRST is deleted and leaves the directory DIR; SECOND is changed by `change` and has no shard of its own, and a shard is
/// kept under the text of DIR.
fn after_deleting_first(change: impl Fn(&mut s3lite_stored_model::VersionEntry)) -> Vec<Vec<u8>> {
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
    let by_body = |entry: &mut s3lite_stored_model::VersionEntry| {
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
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    let mut journal = format.decode(&record).unwrap();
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

#[test]
fn a_shard_under_the_id_of_the_body_of_a_deleted_version_stays_where_another_version_is_listed_under_that_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[apart(SECOND, 100), apart(OTHER_DIR, 200)]);
    let mut journal = format.decode(&record).unwrap();
    // the version of the body SECOND is listed under THIRD, and another version is listed under SECOND
    for entry in &mut journal.versions {
        if entry.listed.id == id_of(SECOND) {
            entry.listed.id = id_of(THIRD);
        } else if entry.listed.id == id_of(OTHER_DIR) {
            entry.listed.id = id_of(SECOND);
        }
    }
    format.set_inline_shard(&mut journal, id_of(SECOND), vec![4; 3]);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(THIRD)], false).unwrap();
    let after = format.decode(&deleted.record.unwrap()).unwrap();
    assert_eq!(format.inline_shard(&after, id_of(SECOND)), Some(&[4; 3][..]));
}
