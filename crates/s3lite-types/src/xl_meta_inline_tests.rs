//! The inline data of an xl.meta: the small objects whose content is stored next to the metadata, as key/value pairs.
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use serde::Serialize;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

fn data_of(entries: &[(&str, &[u8])]) -> XlMetaInlineData {
    let mut data = XlMetaInlineData::default();
    for (name, value) in entries {
        data.replace(name, value);
    }
    data
}

/// A byte that does not start a version of the inline data.
const UNKNOWN_VERSION: u8 = 9;

#[test]
fn values_are_added_found_and_replaced_by_key() {
    let mut data = XlMetaInlineData::from(Vec::new());
    assert!(data.find("a").is_none() && data.entries() == 0);
    data.replace("a", &[1]);
    data.replace("b", &[2, 2]);
    assert_eq!((data.find("a"), data.find("b"), data.find("c")), (Some([1u8].as_slice()), Some([2u8, 2].as_slice()), None));
    assert_eq!(data.entries(), 2);

    data.replace("a", &[3, 3, 3]);
    assert_eq!((data.find("a"), data.entries()), (Some([3u8, 3, 3].as_slice()), 2), "a key is stored once");
    assert_eq!(data.list().0, ["a", "b"]);
    assert!(data.validate().is_ok());
}

#[test]
fn data_with_an_unknown_version_or_a_broken_header_has_nothing_to_find() {
    let valid = data_of(&[("a", &[1])]);
    let mut unknown = valid.clone();
    unknown[0] = UNKNOWN_VERSION;
    assert!(unknown.find("a").is_none());
    assert_eq!(unknown.entries(), 0);
    let mut zero = valid.clone();
    zero[0] = 0;
    assert!(zero.find("a").is_none(), "version zero does not exist");

    let broken_header = XlMetaInlineData(vec![1, 0xc1]);
    assert!(broken_header.find("a").is_none());
    assert_eq!(broken_header.entries(), 0);
    let no_entries = XlMetaInlineData(vec![1, 0x80]);
    assert!(no_entries.find("a").is_none() && no_entries.entries() == 0);
}

#[test]
fn an_entry_that_is_cut_ends_the_search() {
    let mut data = data_of(&[("a", &[1, 1, 1]), ("b", &[2])]);
    let full_length = data.len();
    data.truncate(full_length - 1);
    assert_eq!(data.find("a"), Some([1u8, 1, 1].as_slice()));
    assert!(data.find("b").is_none(), "the cut entry is not found");
    assert!(data.find("c").is_none(), "nor is anything beyond it");
}

#[test]
fn validate_names_what_is_wrong() {
    assert!(XlMetaInlineData::default().validate().is_ok());
    let mut data = data_of(&[("a", &[1]), ("b", &[2])]);
    assert!(data.validate().is_ok());

    let mut unknown = data.clone();
    unknown[0] = UNKNOWN_VERSION;
    assert_eq!(unknown.validate().unwrap_err().to_string(), "xlMetaInlineData: unknown version 0x9");
    assert!(XlMetaInlineData(vec![1, 0xc1]).validate().unwrap_err().to_string().starts_with("xlMetaInlineData: "));

    let full_length = data.len();
    data.truncate(full_length - 1);
    assert!(data.validate().unwrap_err().to_string().starts_with("xlMetaInlineData: "), "a cut value");
    data.truncate(4);
    assert!(data.validate().is_err(), "a cut key");

    // A key with no characters: version, map of one, key "" and a value.
    let empty_key = XlMetaInlineData(vec![1, 0x81, 0xa0, 0xc4, 0x01, 0x07]);
    assert_eq!(empty_key.validate().unwrap_err().to_string(), "xlMetaInlineData: key 0 is length 0");
}

#[test]
fn listing_the_keys_stops_at_the_first_damaged_entry() {
    let (keys, result) = XlMetaInlineData::default().list();
    assert!(keys.is_empty() && result.is_ok());
    let data = data_of(&[("a", &[1]), ("b", &[2])]);
    let (keys, result) = data.list();
    assert_eq!(keys, ["a", "b"]);
    assert!(result.is_ok());

    let mut unknown = data.clone();
    unknown[0] = UNKNOWN_VERSION;
    let (keys, result) = unknown.list();
    assert!(keys.is_empty());
    assert_eq!(result.unwrap_err().to_string(), "xlMetaInlineData: unknown version");

    let (keys, result) = XlMetaInlineData(vec![1, 0xc1]).list();
    assert!(keys.is_empty() && result.is_err());
}

#[test]
fn listing_the_keys_stops_at_a_cut_or_an_empty_key() {
    let data = data_of(&[("a", &[1]), ("b", &[2])]);
    let mut cut = data.clone();
    let full_length = cut.len();
    cut.truncate(full_length - 1);
    let (keys, result) = cut.list();
    assert_eq!(keys, ["a", "b"], "the key before the cut value is listed");
    assert!(result.is_err());
    let empty_key = XlMetaInlineData(vec![1, 0x81, 0xa0, 0xc4, 0x01, 0x07]);
    let (keys, result) = empty_key.list();
    assert!(keys.is_empty());
    assert_eq!(result.unwrap_err().to_string(), "xlMetaInlineData: key 0 is length 0");
}

#[test]
fn repair_keeps_the_entries_before_the_damage() {
    let mut nothing = XlMetaInlineData::default();
    nothing.repair();
    assert!(nothing.is_empty());

    let mut intact = data_of(&[("a", &[1]), ("b", &[2])]);
    let before = intact.clone();
    intact.repair();
    assert_eq!(intact, before);

    let mut unknown = before.clone();
    unknown[0] = UNKNOWN_VERSION;
    unknown.repair();
    assert!(unknown.is_empty());
    let mut broken_header = XlMetaInlineData(vec![1, 0xc1]);
    broken_header.repair();
    assert!(broken_header.is_empty());

    let mut cut = before.clone();
    let full_length = cut.len();
    cut.truncate(full_length - 1);
    cut.repair();
    assert_eq!((cut.find("a"), cut.find("b"), cut.entries()), (Some([1u8].as_slice()), None, 1));
    assert!(cut.validate().is_ok());

    // Entries from an empty key on are dropped.
    let mut empty_key = XlMetaInlineData(vec![1, 0x82, 0xa1, b'a', 0xc4, 0x01, 0x07, 0xa0, 0xc4, 0x01, 0x08]);
    empty_key.repair();
    assert_eq!((empty_key.find("a"), empty_key.entries()), (Some([7u8].as_slice()), 1));
    let mut only_empty_key = XlMetaInlineData(vec![1, 0x81, 0xa0, 0xc4, 0x01, 0x07]);
    only_empty_key.repair();
    assert!(only_empty_key.is_empty(), "nothing is left to keep");
}

#[test]
fn removing_keys_reports_whether_any_was_there() {
    let mut data = data_of(&[("a", &[1]), ("b", &[2]), ("c", &[3])]);
    assert!(!data.remove(&["x"]));
    assert!(data.remove(&["b", "x"]));
    assert_eq!(data.list().0, ["a", "c"]);
    assert!(data.remove(&["a", "c"]));
    assert!(data.is_empty(), "nothing left clears the data");
    assert!(!XlMetaInlineData::default().remove(&["a"]));
}

#[test]
fn removing_many_keys_from_many_entries_gives_the_same_result() {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut data = data_of(&names.map(|name| (name, name.as_bytes())));
    assert!(data.remove(&["a", "b", "c", "d", "e", "f"]));
    assert_eq!(data.list().0, ["g", "h"]);
    assert_eq!(data.find("g"), Some(b"g".as_slice()));
}

#[test]
fn removing_from_damaged_data_keeps_what_could_be_read() {
    let mut data = data_of(&[("a", &[1]), ("b", &[2, 2])]);
    let full_length = data.len();
    data.truncate(full_length - 1);
    assert!(data.remove(&["a"]));
    assert!(data.is_empty(), "the cut entry is not kept");
}

#[test]
fn replacing_in_damaged_data_keeps_the_entries_before_the_damage() {
    let mut data = data_of(&[("a", &[1]), ("b", &[2, 2])]);
    let full_length = data.len();
    data.truncate(full_length - 1);
    data.replace("c", &[3]);
    assert_eq!(data.list().0, ["a", "c"]);
    let mut unknown_header = XlMetaInlineData(vec![UNKNOWN_VERSION, 1, 2]);
    unknown_header.replace("a", &[1]);
    assert_eq!(unknown_header.list().0, ["a"], "what has no map header starts over");
}

#[test]
fn serializing_writes_the_keys_in_order_and_refuses_keys_without_values() {
    let mut data = XlMetaInlineData::default();
    data.serialize(0, &[b"k1".as_slice(), b"k2".as_slice()], &[[1u8].as_slice(), [2u8, 2].as_slice()]);
    assert_eq!(data.list().0, ["k1", "k2"]);
    let mut sized = XlMetaInlineData::default();
    sized.serialize(100, &[b"k1".as_slice(), b"k2".as_slice()], &[[1u8].as_slice(), [2u8, 2].as_slice()]);
    assert_eq!(sized, data, "the size is a capacity hint");
    data.serialize(-1, &[], &[]);
    assert!(data.is_empty());
}

#[test]
#[should_panic(expected = "keys/value number mismatch")]
fn serializing_more_keys_than_values_is_a_programming_error() {
    XlMetaInlineData::default().serialize(0, &[b"k".as_slice()], &[]);
}

#[test]
fn the_bytes_of_the_data_are_reachable_through_the_vector_it_wraps() {
    let mut data = XlMetaInlineData::default();
    data.push(1);
    assert_eq!(data.0, vec![1]);
    assert!(data.version_ok());
    data.0.clear();
    assert!(data.version_ok(), "no data has no version to be wrong");
    assert!(data.after_version().is_empty());
}

#[test]
fn many_keys_are_removed_from_few_entries() {
    let mut data = data_of(&[("a", &[1]), ("b", &[2]), ("c", &[3])]);
    assert!(data.remove(&["a", "c", "x", "y", "z", "w"]));
    assert_eq!(data.list().0, ["b"]);
}

#[test]
fn a_cut_inside_a_key_is_found_by_every_reader_of_the_entries() {
    let mut data = data_of(&[("the-first-key-of-the-data", &[1, 1, 1]), ("the-second-key-of-the-data", &[2, 2, 2])]);
    let cut_at = data.len() - 3 - 5 - 8;
    data.truncate(cut_at);
    assert!(data.validate().is_err());
    assert!(data.find("the-second-key-of-the-data").is_none());
    let (keys, result) = data.list();
    assert_eq!(keys, ["the-first-key-of-the-data"]);
    assert!(result.is_err());
    data.repair();
    assert_eq!(data.list().0, ["the-first-key-of-the-data"]);
}
