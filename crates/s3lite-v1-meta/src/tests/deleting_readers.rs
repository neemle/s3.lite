//! What the third review of the deletes and the renames found: a version that reads the shard of another through its data
//! directory, the id of the version a reader looks under, and the marker of a delete that takes the id of a free version.
//! Where the server loses data the test states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;

use super::deleting::{inline, placed};
use super::deleting_review::id_of;
use super::deleting_support::{record_of, removal, removal_of_tiered, tiered};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::drive_format;

#[test]
fn a_replacement_of_a_shard_another_version_reads_is_refused_unless_it_writes_the_same_bytes() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND names the id of FIRST as its data directory and has no shard of its own: it reads the one of FIRST
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    // other bytes would be read by SECOND as its own, and a replacement kept on the disk would be read after them
    assert!(format.with_renamed_version(&record, &inline(FIRST, 300, 7), false).is_err());
    assert!(format.with_renamed_version(&record, &info(FIRST, 300), false).is_err());
    assert!(format.with_renamed_version(&record, &marker_info(FIRST, 300), false).is_err());
    // the same bytes change nothing for it, and no other key is made
    let renamed = format.with_renamed_version(&record, &inline(FIRST, 300, 1), false).unwrap();
    let journal = format.decode(&renamed.record).unwrap();
    assert_eq!(journal.inline.len(), 1);
    assert_eq!(format.inline_shard(&journal, id_of(FIRST)), Some(&[1; 3][..]));
    assert_eq!(format.inline_shard(&journal, id_of(SECOND)), Some(&[1; 3][..]));
}

#[test]
fn a_shard_is_kept_for_the_version_that_reads_it_by_the_id_of_its_body() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    // the header of the version that reads it lists another id than its body has, and a shard is kept under that other id
    let mut journal = format.decode(&record).unwrap();
    let reader = journal.versions.iter_mut().find(|entry| entry.listed.id == id_of(SECOND)).unwrap();
    reader.listed.id = id_of(THIRD);
    format.set_inline_shard(&mut journal, id_of(THIRD), vec![9; 3]);
    let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(FIRST)], false).unwrap();
    let after = format.decode(&deleted.record.unwrap()).unwrap();
    assert!(after.inline.iter().any(|item| item.key == FIRST.as_bytes()), "the shard the body id reads through is kept");
}

#[test]
fn the_marker_of_a_delete_and_the_free_version_of_the_content_it_tracks_do_not_share_an_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[tiered(FIRST, 100)]);
    let marking = |free: &str| {
        let mut asked = removal_of_tiered(FIRST, free);
        asked.deleted = true;
        asked.mod_time = marker_info(FIRST, 300).mod_time;
        asked
    };
    assert!(format.without_versions(&record, &[marking(FIRST)], false).is_err());
    let deleted = format.without_versions(&record, &[marking(THIRD)], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 2);
}
