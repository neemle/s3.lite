//! Records that only odd writes leave: what the server's listers, readers and writers make of them, the port makes of
//! them in the same words, so that a version is never lost to a scan or carried into a record the readers refuse.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, UnreadableVersion, Version};
use s3lite_time::Timestamp;
use s3lite_types::cmd::XlMetaV2;

use super::reading::indexed;
use super::reading_support::{
    ID_A, NANOS, STAMP, TEXT_A, bin, body, compare, header, list, map, number, object_fields, older,
};
use super::versions_support::compare_listing;
use super::loading::Item;
use super::writing_repair::{Pieces, open, replaced};
use super::writing_support::{FIRST, SECOND, THIRD, add_alike, info, same_add, same_update, server_add, update_alike};
use crate::drive_format;

/// A record whose first object the server's update gave the time of the epoch.
fn epoch_record() -> Vec<u8> {
    let first = same_add(open(), &[], &info(FIRST, 100), "object");
    let first = same_add(open(), &first, &info(SECOND, 50), "older");
    let mut epoch = info(FIRST, 100);
    epoch.mod_time = Timestamp::epoch();
    same_update(open(), &first, &epoch, "epoch")
}

#[test]
fn a_record_with_an_epoch_time_is_listed_and_read_as_the_server_does() {
    let record = epoch_record();
    compare_listing(&record, "epoch");
    for id in ["", FIRST, SECOND] {
        for (free, data) in [(false, false), (true, true)] {
            compare(&record, id, free, data, "epoch");
        }
    }
}

#[test]
fn an_entry_the_server_would_not_add_is_not_added() {
    let format = drive_format(open());
    let journal = format.decode(&epoch_record()).unwrap();
    let epoch = journal.versions.iter().find(|entry| entry.listed.modified_ns == 0).unwrap().clone();
    assert!(format.add(&mut Journal::default(), epoch).is_err());
    let mut found = info(THIRD, 10);
    found.mod_time = Timestamp::epoch();
    assert!(server_add(open(), &[], &found).is_err());
}

fn stored_object() -> Vec<u8> {
    body(1, "V2Obj", map(&object_fields(ID_A, &[], &[])))
}

/// A version the server refuses for a field the codec does not read for its type.
fn refused_object() -> Vec<u8> {
    let object = map(&object_fields(ID_A, &[], &[]));
    map(&[("Type", number(1)), ("V2Obj", object), ("DelObj", number(5)), ("v", number(STAMP as i64))])
}

#[test]
fn a_malformed_list_of_versions_is_refused_whichever_of_two_comes_last() {
    let (valid, refused) = (vec![stored_object()], vec![refused_object()]);
    let orders = [(&refused, &valid), (&valid, &refused), (&valid, &valid)];
    for (at, (first, second)) in orders.into_iter().enumerate() {
        let payload = map(&[("Versions", list(first)), ("Versions", list(second))]);
        for minor in [0, 1, 2] {
            let record = older(minor, &payload, &[]);
            let case = format!("order {at}, minor {minor}");
            let server = XlMetaV2::with_settings(open()).load(&record).is_ok();
            assert_eq!(drive_format(open()).decode(&record).is_ok(), server, "{case}");
            add_alike(open(), &record, &info(THIRD, 300), &case);
        }
    }
}

/// An object body of two parts with one of its columns replaced, and a byte behind it.
fn columns_of_another_length(name: &str, column: Vec<u8>) -> Vec<u8> {
    let mut fields = object_fields(ID_A, &[], &[]);
    fields.iter_mut().filter(|(key, _)| *key == name).for_each(|(_, value)| *value = column.clone());
    let mut stored = body(1, "V2Obj", map(&fields));
    stored.push(0xc0);
    stored
}

#[test]
fn part_columns_of_another_length_are_written_as_the_server_writes_them() {
    let two = [number(5), number(6)];
    let columns = [
        ("PartASizes", list(&[number(7)])),
        ("PartASizes", list(&[number(7), number(8), number(9)])),
        ("PartSizes", list(&two[..1])),
        ("PartNums", list(&two[..1])),
        ("PartIdx", list(&[bin(b"i")])),
        ("PartETags", list(&[])),
    ];
    for (at, (name, column)) in columns.into_iter().enumerate() {
        let case = format!("{name} {at}");
        let record = indexed(&[(header(3, ID_A, NANOS, 1, 0), columns_of_another_length(name, column))]);
        if XlMetaV2::with_settings(open()).load(&record).is_err() {
            continue;
        }
        update_alike(open(), &record, &info(TEXT_A, 200), &case);
        add_alike(open(), &record, &info(SECOND, 300), &case);
        compare(&record, "", true, true, &case);
        compare_listing(&record, &case);
    }
}

#[test]
fn the_repair_of_an_old_index_over_columns_of_another_length_is_the_server_s() {
    let ints = |sizes: &[i64]| Item::List(sizes.iter().map(|size| Item::Int(*size)).collect());
    let sizes: [&[i64]; 3] = [&[10], &[10 << 20], &[10, 10, 10]];
    for (at, sizes) in sizes.into_iter().enumerate() {
        for padded in [false, true] {
            let columns = vec![
                ("PartNums", ints(&[1, 2])),
                ("PartSizes", ints(&[10, 10])),
                ("PartASizes", ints(sizes)),
                ("PartIdx", Item::List(vec![Item::Bin(b"one"), Item::Bin(b"two")])),
            ];
            let system = vec![("X-S3lite-Internal-compression", Item::Bin(b"klauspost/compress/s2"))];
            let mut stored = stored_body(Pieces { columns, system, user: Vec::new() });
            if padded {
                stored.push(0xc0);
            }
            let record = replaced(2, stored);
            let case = format!("sizes {at}, padded {padded}");
            update_alike(open(), &record, &info(FIRST, 200), &case);
            add_alike(open(), &record, &info(SECOND, 300), &case);
            compare(&record, "", true, true, &case);
            compare_listing(&record, &case);
        }
    }
}

fn stored_body(pieces: Pieces<'_>) -> Vec<u8> {
    super::writing_repair::body(1_710_000_000, pieces)
}

#[test]
fn an_entry_that_holds_no_version_is_not_judged_by_its_time() {
    let format = drive_format(open());
    let mut entry = format.decode(&epoch_record()).unwrap().versions.remove(1);
    entry.version = Version::Unreadable(UnreadableVersion {
        id: entry.listed.id,
        modified_ns: entry.listed.modified_ns,
        kind: entry.listed.kind,
        reason: MetadataError::Corrupt("type"),
        body: Vec::new(),
    });
    let mut journal = Journal::default();
    assert_eq!(format.add(&mut journal, entry), Ok(()));
    assert_eq!(journal.versions.len(), 1);
}
