//! The versions the server writes again while it loads an indexed record with bodies of an older form.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, StoredRecord};

use super::loading::{Item, encoded, version};
use super::support::{codec, container, file};
use crate::body::{VERSION, Value, get, get_mut};

use Item::{Bin, Int, List, Map};

const PREFIX: &str = "x-s3lite-internal-";

/// An indexed record of one version with bodies of the given form.
fn indexed(form: u8, kind: u8, body: &[u8]) -> Result<StoredRecord, MetadataError> {
    let mut header = vec![0x97, 0xc4, 16];
    header.extend_from_slice(&[0; 16]);
    header.extend_from_slice(&[0, 0xc4, 4, 0, 0, 0, 0, kind, 0, 0, 0]);
    codec().read_stored(&file(3, form, &vec![(header, body.to_vec())]))
}

fn body_after(form: u8, kind: u8, body: &[u8]) -> Vec<u8> {
    indexed(form, kind, body).unwrap().versions.remove(0).body
}

#[test]
fn an_old_marker_with_a_replication_time_is_written_again() {
    let time = format!("{PREFIX}replication-timestamp");
    let marker = |value: &'static [u8]| {
        let system = Map(vec![(time.as_str(), Bin(value))]);
        encoded(&version(2, "DelObj", Map(vec![("MetaSys", system)])))
    };
    let body = marker(b"2024-01-02T03:04:05+02:00");
    let written = body_after(1, 2, &body);
    let utc = b"2024-01-02T01:04:05Z";
    assert!(written.windows(utc.len()).any(|window| window == utc));
    assert_eq!(body_after(2, 2, &body), body);
    let unread = body_after(1, 2, &marker(b"yesterday"));
    assert!(unread.windows(9).any(|window| window == b"yesterday"));
    let plain = encoded(&version(2, "DelObj", Map(Vec::new())));
    assert_eq!(body_after(1, 2, &plain), plain);
    assert_eq!(body_after(1, 2, &[0xc1]), [0xc1]);
    let none = encoded(&Map(Vec::new()));
    assert_eq!(indexed(1, 2, &none), Err(MetadataError::Damaged));
}

/// An object of a release that wrote compression indexes it should not have.
fn compressed(stamp: i64, sizes: Vec<i64>, indexes: Item<'static>) -> Vec<u8> {
    let key = "X-S3lite-Internal-compression";
    let mut object = vec![
        ("MetaSys", Map(vec![(key, Bin(b"klauspost/compress/s2"))])),
        ("PartASizes", List(sizes.into_iter().map(Int).collect())),
    ];
    object.push(("PartIdx", indexes));
    encoded(&Map(vec![("Type", Int(1)), ("V2Obj", Map(object)), ("v", Int(stamp))]))
}

fn holds(body: &[u8], wanted: &[u8]) -> bool {
    body.windows(wanted.len()).any(|window| window == wanted)
}

#[test]
fn the_index_of_a_small_part_is_dropped() {
    let both = || List(vec![Bin(b"PartIdx-one"), Bin(b"two")]);
    let body = compressed(1_710_000_000, vec![10, 10 << 20], both());
    let written = body_after(2, 1, &body);
    assert!(!holds(&written, b"PartIdx-one") && holds(&written, b"two"));
    let second = body_after(2, 1, &compressed(1_710_000_000, vec![10 << 20, 10], both()));
    assert!(holds(&second, b"PartIdx-one") && !holds(&second, b"two"));
    let none = body_after(2, 1, &compressed(1_710_000_000, vec![10, 20], both()));
    assert!(
        !holds(&none, b"\xa7PartIdx"),
        "an index of nothing but empty entries goes"
    );
    for kept in [
        compressed(1_701_471_618, vec![10, 20], both()),
        compressed(1_730_156_418, vec![10, 20], both()),
        compressed(1_710_000_000, vec![10 << 20], List(vec![Bin(b"PartIdx")])),
    ] {
        assert_eq!(body_after(2, 1, &kept), kept);
    }
    assert_eq!(body_after(3, 1, &body), body);
    let damaged = body[..body.len() - 1].to_vec();
    assert_eq!(body_after(2, 1, &damaged), damaged);
    let empty = body_after(2, 1, &compressed(1_710_000_000, Vec::new(), List(Vec::new())));
    assert!(holds(&empty, b"PartIdx"));
}

#[test]
fn a_rewrite_that_has_no_record_for_its_type_is_damaged() {
    let object = compressed(1_710_000_000, vec![1], List(vec![Bin(b"PartIdx")]));
    let mut retyped = object.clone();
    retyped[6] = 2;
    assert_eq!(indexed(2, 1, &retyped), Err(MetadataError::Damaged));
    assert!(codec().read_stored(&container(&[3, 3, 0], &[])).is_ok());
}

#[test]
fn only_the_replication_times_of_an_old_marker_are_turned_to_utc() {
    let time = format!("{PREFIX}replica-timestamp");
    let kept: &[u8] = b"2024-01-02T03:04:05+02:00";
    let system = Map(vec![(time.as_str(), Bin(kept)), ("other", Bin(kept))]);
    let body = encoded(&version(2, "DelObj", Map(vec![("MetaSys", system)])));
    let written = body_after(1, 2, &body);
    assert!(holds(&written, kept) && holds(&written, b"2024-01-02T01:04:05Z"));
}

#[test]
fn an_index_that_is_empty_already_or_not_there_changes_nothing() {
    let empty = compressed(1_710_000_000, vec![10], List(vec![Bin(b"")]));
    assert_eq!(body_after(2, 1, &empty), empty);
    let marks = Bin(b"\xa7PartIdx-Internal-compression\xc4\x15klauspost/compress/s2");
    let object = Map(vec![("MetaSys", Map(vec![("note", marks)]))]);
    let none = encoded(&Map(vec![
        ("Type", Int(1)),
        ("V2Obj", object),
        ("v", Int(1_710_000_000)),
    ]));
    assert_eq!(body_after(2, 1, &none), none);
}

#[test]
fn a_value_that_is_no_record_has_no_fields() {
    let mut value = Value::Nil;
    assert_eq!(get(&value, VERSION, "Type"), None);
    assert_eq!(get_mut(&mut value, VERSION, "Type"), None);
}

#[test]
fn an_older_object_without_the_marks_of_an_index_stays_as_stored() {
    let plain = encoded(&version(1, "V2Obj", Map(Vec::new())));
    assert_eq!(body_after(1, 1, &plain), plain);
    assert_eq!(body_after(2, 1, &plain), plain);
}

#[test]
fn the_columns_the_repair_covers_are_the_ones_with_a_size() {
    use crate::rules::upgrade::discard_indexes;
    use s3lite_stored_model::Parts;
    let with = |sizes: Option<Vec<i64>>, indexes: Vec<&[u8]>| Parts {
        client_sizes: sizes,
        indexes: Some(indexes.into_iter().map(<[u8]>::to_vec).collect()),
        ..Parts::default()
    };
    let mut none = Parts::default();
    assert!(!discard_indexes(&mut none));
    let mut unsized_parts = with(None, vec![b"one"]);
    assert!(!discard_indexes(&mut unsized_parts) && unsized_parts.indexes.is_some());
    // the column goes with the last index it covers, whatever follows
    let mut surplus = with(Some(vec![10]), vec![b"one", b"two"]);
    assert!(discard_indexes(&mut surplus) && surplus.indexes.is_none());
    // an index that is left keeps it
    let mut kept = with(Some(vec![10, 10 << 20]), vec![b"one", b"two"]);
    assert!(discard_indexes(&mut kept));
    assert_eq!(kept.indexes, Some(vec![Vec::new(), b"two".to_vec()]));
    let mut none_small = with(Some(vec![10 << 20]), vec![b"one"]);
    assert!(!discard_indexes(&mut none_small));
    let mut later = with(Some(vec![10 << 20, 10, 10]), vec![b"one", b"two", b""]);
    assert!(discard_indexes(&mut later));
    assert_eq!(later.indexes, Some(vec![b"one".to_vec(), Vec::new(), Vec::new()]));
    let mut empty_first = with(Some(vec![10, 10]), vec![b"", b"two"]);
    assert!(discard_indexes(&mut empty_first) && empty_first.indexes.is_none());
}
