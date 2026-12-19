//! A shard another version reads is not dropped with the version that owned it, and is not replaced by a write.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirId, Journal, MetadataError, Version};

use super::deleting_review::id_of;
use super::deleting_support::record_of;
use super::writing_support::{FIRST, SECOND, info, settings};
use crate::drive_format;

/// The shard of the first version, which the second reads through a data directory named like the id of the first.
fn shared() -> (crate::V1MetadataFormat, Journal) {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let mut journal = format.decode(&record_of(setup, &[info(FIRST, 100), info(SECOND, 200)])).unwrap();
    for entry in &mut journal.versions {
        if let Version::Object(object) = &mut entry.version
            && entry.listed.id == id_of(SECOND)
        {
            object.data_dir = DataDirId(id_of(FIRST).0);
        }
    }
    format.set_inline_shard(&mut journal, id_of(FIRST), b"x".to_vec());
    (format, journal)
}

#[test]
fn a_shard_another_version_reads_is_put_back_after_its_owner_went() {
    let (format, mut journal) = shared();
    let held = journal.inline.clone();
    format.remove(&mut journal, id_of(FIRST)).unwrap();
    assert!(journal.inline.is_empty());
    format.keep_readable_inline(&mut journal, &held, None);
    assert_eq!(format.inline_shard(&journal, id_of(SECOND)), Some(&b"x"[..]));
    format.keep_readable_inline(&mut journal, &held, None);
    assert_eq!(journal.inline.len(), 1);
}

#[test]
fn a_shard_nobody_reads_stays_dropped() {
    let (format, mut journal) = shared();
    let held = journal.inline.clone();
    format.remove(&mut journal, id_of(FIRST)).unwrap();
    format.remove(&mut journal, id_of(SECOND)).unwrap();
    format.keep_readable_inline(&mut journal, &held, None);
    assert!(journal.inline.is_empty());
}

#[test]
fn a_write_may_not_replace_a_shard_another_version_reads() {
    let (format, journal) = shared();
    let refused = Err(MetadataError::Invalid("a shard another version reads"));
    assert_eq!(format.protect_readers(&journal, id_of(FIRST), Some(b"y")), refused);
    assert_eq!(format.protect_readers(&journal, id_of(FIRST), None), refused);
    assert_eq!(format.protect_readers(&journal, id_of(FIRST), Some(b"x")), Ok(()));
    assert_eq!(format.protect_readers(&journal, id_of(SECOND), Some(b"y")), Ok(()));
}
