//! What the review of the deletes and the renames found: the shard a version keeps under its id when another version names
//! that key as its data directory, the versions that have no shards, and the free versions whose id or time cannot be used.
//! Where the server loses data the test states the safe behaviour; the deviation is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Version, VersionId};
use s3lite_types::cmd::XlMetaSettings;

use super::deleting::{apart, inline, placed};
use super::deleting_support::{delete_alike, record_of, removal, removal_of_tiered, tiered};
use super::older::older;
use super::renamed::{FREE, both, with};
use super::support::{file, pieces};
use super::writing_support::{FIRST, SECOND, info, marker_info, prefixes, settings};
use crate::drive_format;

const MIXED: &str = "abcdefab-cdef-4abc-8def-abcdefabcdef";
const NIL: &str = "00000000-0000-0000-0000-000000000000";

pub(super) fn id_of(text: &str) -> VersionId {
    VersionId(*uuid::Uuid::parse_str(text).unwrap().as_bytes())
}

/// The bodies of the record with no algorithm named and no shards, as the server loads a version that has none.
fn without_shards(body: &mut [u8]) {
    for (from, to) in [
        (&b"EcAlgo\x01"[..], &b"EcAlgo\x00"[..]),
        (b"CSumAlgo\x01", b"CSumAlgo\x00"),
        (b"EcM\x02", b"EcM\x00"),
        (b"EcN\x02", b"EcN\x00"),
    ] {
        let at = body.windows(from.len()).position(|window| window == from).unwrap();
        body[at..at + to.len()].copy_from_slice(to);
    }
}

pub(super) fn shardless(record: &[u8], place: usize) -> Vec<u8> {
    let mut entries = pieces(record);
    without_shards(&mut entries[place].1);
    file(3, 3, &entries)
}

/// The record with the object at `place` of no time at all.
pub(super) fn untimed(setup: XlMetaSettings, record: &[u8], place: usize) -> Vec<u8> {
    let format = drive_format(setup);
    let mut journal = format.decode(record).unwrap();
    journal.versions[place].listed.modified_ns = 0;
    if let Version::Object(object) = &mut journal.versions[place].version {
        object.modified_ns = 0;
    }
    format.encode(&journal).unwrap()
}

pub(super) fn kept_shard(setup: XlMetaSettings, record: &Option<Vec<u8>>, id: VersionId) -> Option<Vec<u8>> {
    let format = drive_format(setup);
    let journal = format.decode(record.as_ref().unwrap()).unwrap();
    format.inline_shard(&journal, id).map(<[u8]>::to_vec)
}

#[test]
fn a_shard_another_version_reads_through_its_data_directory_stays_when_the_version_under_that_key_goes() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    // the object FIRST keeps its shard under its id; SECOND names that text as its data directory and reads the shard there
    let record = record_of(setup, &[inline(FIRST, 100, 1), placed(info(SECOND, 200), FIRST)]);
    let format = drive_format(setup);
    assert_eq!(kept_shard(setup, &Some(record.clone()), id_of(SECOND)), Some(vec![1; 3]));
    for (case, asked) in [("removed", removal(FIRST)), ("replaced by a marker", marker_info(FIRST, 300))] {
        let deleted = format.without_versions(&record, &[asked], false).unwrap();
        assert_eq!(kept_shard(setup, &deleted.record, id_of(SECOND)), Some(vec![1; 3]), "{case}");
    }
    // the shard of a version that goes with nobody naming its key is dropped as before
    let alone = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let deleted = format.without_versions(&alone, &[removal(FIRST)], false).unwrap();
    assert!(format.decode(&deleted.record.unwrap()).unwrap().inline.is_empty());
    delete_alike(setup, &alone, &[removal(FIRST)], false, "nobody names the key");
}

#[test]
fn the_shard_of_a_version_is_dropped_under_the_key_it_was_written_under_whatever_the_spelling_of_its_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(MIXED, 100, 1), apart(SECOND, 200)]);
    let upper = MIXED.to_uppercase();
    let bare = MIXED.replace('-', "");
    let mut expiry = removal(&upper);
    expiry.expire_restored = true;
    let tiered_inline = {
        let mut found = tiered(MIXED, 100);
        found.data = Some(vec![4; 3]);
        found.metadata.insert("x-s3lite-internal-inline-data".to_string(), "true".to_string());
        found
    };
    let restored = record_of(setup, &[tiered_inline, apart(SECOND, 200)]);
    for (case, source, asked) in [
        ("removed", &record, removal(&upper)),
        ("removed without hyphens", &record, removal(&bare)),
        ("replaced by a marker", &record, marker_info(&upper, 300)),
        ("restore expired", &restored, expiry),
    ] {
        assert_eq!(format.decode(source).unwrap().inline.len(), 1, "{case}: a shard to drop");
        let deleted = format.without_versions(source, &[asked], false).unwrap();
        let after = format.decode(&deleted.record.unwrap()).unwrap();
        assert!(after.inline.is_empty(), "{case}");
    }
}

fn zero_shard_cases(setup: XlMetaSettings) -> Vec<(&'static str, Vec<u8>)> {
    let plain = shardless(&record_of(setup, &[info(FIRST, 100), apart(SECOND, 200)]), 1);
    let null = shardless(&record_of(setup, &[tiered("", 100), apart(SECOND, 200)]), 1);
    vec![("an object", plain), ("the null object of a tier", null)]
}

#[test]
fn a_rename_over_a_version_without_shards_hands_back_no_directory() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = shardless(&record_of(setup, &[info(FIRST, 100)]), 0);
        // the version that arrives names the same directory: the server finds none for the one it replaces
        both(setup, &record, &info(FIRST, 300), "over a version without shards");
        let renamed = drive_format(setup).with_renamed_version(&record, &info(FIRST, 300), false).unwrap();
        assert!(renamed.old_data_dir.is_empty());
    }
}

#[test]
fn a_version_without_shards_is_read_as_the_server_reads_it() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        for (case, record) in zero_shard_cases(setup) {
            for id in [FIRST, SECOND, ""] {
                // the server panics on the free version of a tier it is given no id for
                if id.is_empty() && case.contains("tier") {
                    continue;
                }
                both(setup, &record, &info(id, 300), &format!("{case}: written over {id:?}"));
                delete_alike(setup, &record, &[removal(id)], true, &format!("{case}: removed {id:?}"));
            }
            both(setup, &record, &with(removal_of_tiered("", FREE)), &format!("{case}: tiered content tracked"));
            let tracked = removal_of_tiered("", FREE);
            delete_alike(setup, &record, &[tracked], true, &format!("{case}: the tier of the null version"));
        }
    }
}

#[test]
fn a_version_without_shards_that_names_a_tier_keeps_its_free_version_in_every_form_of_the_container() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = shardless(&record_of(setup, &[tiered("", 100), apart(SECOND, 200)]), 1);
    let bodies: Vec<Vec<u8>> = pieces(&record).into_iter().map(|(_, body)| body).collect();
    let mut stored = vec![("the current form", record)];
    stored.extend((0..=2).map(|minor| ("an older form", older(minor, &bodies, &[]))));
    for (case, bytes) in stored {
        assert_eq!(format.decode(&bytes).unwrap().versions.len(), 2, "{case}");
        let asked = with(removal_of_tiered("", FREE));
        let renamed = format.with_renamed_version(&bytes, &asked, false).unwrap();
        let journal = format.decode(&renamed.record).unwrap();
        assert!(journal.versions.iter().any(|entry| entry.flags.free_version), "{case}: the free version");
        assert_eq!(journal.versions.len(), 3, "{case}");
    }
}

#[test]
fn a_tiered_object_of_no_time_whose_directory_stays_is_deleted_only_with_a_free_version_id_the_server_takes() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = untimed(setup, &record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]), 1);
    // the server stops at an id it cannot parse, and the content of the tier would be left with nothing that tracks it
    for (case, asked) in [("no id", removal(FIRST)), ("not an id", removal_of_tiered(FIRST, "not a uuid"))] {
        assert!(format.without_versions(&record, &[asked], false).is_err(), "{case}");
    }
    // with an id it takes the server goes on without the free version of a version of no time, where another version keeps
    // the directory; the content of the tier stays untracked there, as it does for the server
    let deleted = format.without_versions(&record, &[removal_of_tiered(FIRST, FREE)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the other version keeps the directory");
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 1);
    // where nobody keeps the directory the content of the tier would be left with nothing that tracks it
    let alone = untimed(setup, &record_of(setup, &[tiered(FIRST, 100)]), 0);
    assert!(format.without_versions(&alone, &[removal_of_tiered(FIRST, FREE)], false).is_err());
}

#[test]
fn a_free_version_of_the_nil_id_is_refused() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let held = record_of(setup, &[tiered("", 100), info(SECOND, 200)]);
    assert!(format.with_renamed_version(&held, &with(removal_of_tiered("", NIL)), false).is_err());
    let apart_held = record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]);
    assert!(format.without_versions(&apart_held, &[removal_of_tiered(FIRST, NIL)], false).is_err());
    // the null object it would sort in front of is still there to be replaced
    let renamed = format.with_renamed_version(&held, &with(removal_of_tiered("", FREE)), false).unwrap();
    assert_eq!(format.decode(&renamed.record).unwrap().versions.len(), 3);
}

#[test]
fn an_object_that_names_no_algorithm_is_unreadable_for_it_and_is_moved_to_its_tier_as_the_server_moves_it() {
    use s3lite_stored_model::MetadataError;
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(FIRST, 100)]);
    for (name, from, to) in [("coding algorithm", &b"EcAlgo\x01"[..], &b"EcAlgo\x00"[..]), ("checksum algorithm", b"CSumAlgo\x01", b"CSumAlgo\x00")] {
        let mut entries = pieces(&record);
        let at = entries[0].1.windows(from.len()).position(|window| window == from).unwrap();
        entries[0].1[at..at + to.len()].copy_from_slice(to);
        assert_eq!(super::support::reason(&file(3, 3, &entries)), MetadataError::Invalid(name));
    }
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = shardless(&record_of(setup, &[info(FIRST, 100), apart(SECOND, 200)]), 1);
        let mut moved = removal(FIRST);
        moved.transition_status = "complete".to_string();
        moved.transitioned_obj_name = "tiered-name".to_string();
        moved.transition_version_id = "tier-version".to_string();
        moved.transition_tier = "COLD".to_string();
        delete_alike(setup, &record, &[moved], false, "moved to its tier");
    }
}

#[test]
fn a_rename_over_a_version_with_fewer_data_than_parity_shards_hands_back_no_directory() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let mut entries = pieces(&record_of(setup, &[info(FIRST, 100)]));
    let at = entries[0].1.windows(4).position(|window| window == b"EcM\x02").unwrap();
    entries[0].1[at + 3] = 1;
    let record = file(3, 3, &entries);
    both(setup, &record, &info(FIRST, 300), "over a version with fewer data shards");
    let renamed = drive_format(setup).with_renamed_version(&record, &info(FIRST, 300), false).unwrap();
    assert!(renamed.old_data_dir.is_empty());
}
