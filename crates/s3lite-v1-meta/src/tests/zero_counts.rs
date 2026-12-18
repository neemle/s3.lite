//! A version whose shards are not counted (and whose algorithms are named) names no data directory to hand back.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;

use super::deleting_support::record_of;
use super::renamed::both;
use super::support::{file, pieces};
use super::writing_support::{FIRST, info, settings};
use crate::drive_format;

#[test]
fn a_rename_over_a_version_with_no_shards_counted_hands_back_no_directory() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let mut entries = pieces(&record_of(setup, &[info(FIRST, 100)]));
    for (from, to) in [(&b"EcM\x02"[..], &b"EcM\x00"[..]), (b"EcN\x02", b"EcN\x00")] {
        let at = entries[0].1.windows(from.len()).position(|window| window == from).unwrap();
        entries[0].1[at..at + to.len()].copy_from_slice(to);
    }
    let record = file(3, 3, &entries);
    both(setup, &record, &info(FIRST, 300), "over a version whose shards are not counted");
    let renamed = drive_format(setup).with_renamed_version(&record, &info(FIRST, 300), false).unwrap();
    assert!(renamed.old_data_dir.is_empty());
}
