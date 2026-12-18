//! What the third review of the deletes and the renames found: a version that reads the shard of another through its data
//! directory, the id of the version a reader looks under, and the marker of a delete that takes the id of a free version.
//! Where the server loses data the test states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;

use super::deleting::{inline, placed};
use super::deleting_review::id_of;
use super::deleting_support::{record_of, removal, removal_of_tiered, tiered};
use super::support::{file, pieces};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::drive_format;

#[test]
fn a_replacement_that_carries_data_does_not_overwrite_the_shard_a_version_reads_through_the_directory() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND names the id of FIRST as its data directory and has no shard of its own: it reads the one of FIRST
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    let renamed = format.with_renamed_version(&record, &inline(FIRST, 300, 7), false).unwrap();
    let journal = format.decode(&renamed.record).unwrap();
    assert_eq!(format.inline_shard(&journal, id_of(FIRST)), Some(&[7; 3][..]), "the new FIRST reads its own");
    assert_eq!(format.inline_shard(&journal, id_of(SECOND)), Some(&[1; 3][..]), "SECOND keeps the bytes it read");
}

#[test]
fn a_shard_is_kept_for_the_version_that_reads_it_by_the_id_of_its_body() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    // the header of the version that reads it lists another id than its body has, and a shard is kept under that other id
    let mut entries = pieces(&record);
    let (from, to) = (id_of(SECOND).0, id_of(THIRD).0);
    let at = entries[0].0.windows(16).position(|window| window == from).unwrap();
    entries[0].0[at..at + 16].copy_from_slice(&to);
    let mut journal = format.decode(&file(3, 3, &entries)).unwrap();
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
