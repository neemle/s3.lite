//! The msgp codecs of the two NSScanner messages: the bytes a reference peer puts on the wire, and what a broken
//! or hostile one gets back. The expectations are written from the msgpack specification and the field table of
//! this crate, not from the encoder's own output.
use super::*;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};

/// The bytes of a hex string, for the golden wire values.
fn bytes_of(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn entry(size: i64, objects: u64) -> DataUsageEntry {
    let mut entry = DataUsageEntry::default();
    entry.size = size;
    entry.objects = objects;
    entry
}

fn cache(name: &str, size: i64) -> DataUsageCache {
    let mut cache = DataUsageCache::default();
    cache.info.name = name.into();
    cache.info.next_cycle = 3;
    cache.cache.insert(name.into(), entry(size, 1));
    cache
}

fn options(disk_id: &str, scan_mode: isize, with_cache: Option<DataUsageCache>) -> NsScannerOptions {
    NsScannerOptions { disk_id: disk_id.into(), scan_mode, cache: with_cache.map(Box::new) }
}

fn response(update: Option<DataUsageEntry>, final_: Option<DataUsageCache>) -> NsScannerResp {
    NsScannerResp { update: update.map(Box::new), final_: final_.map(Box::new) }
}

#[test]
fn an_option_without_a_cache_is_a_map_of_three_ending_in_a_nil() {
    let encoded = options("d1", 1, None).marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex_of(&encoded), "83a26964a26431a16d01a163c0");
}

#[test]
fn the_scan_mode_takes_the_smallest_integer_marker() {
    for (mode, marker) in [
        (0_isize, "00"),
        (127, "7f"),
        (-1, "ff"),
        (-32, "e0"),
        (-33, "d0df"),
        (-128, "d080"),
        (-129, "d1ff7f"),
        (128, "d10080"),
        (100_000, "d2000186a0"),
        (i64::MAX as isize, "d37fffffffffffffff"),
    ] {
        let encoded = hex_of(&options("", mode, None).marshal_msg(Vec::new()).unwrap());
        assert_eq!(encoded, format!("83a26964a0a16d{marker}a163c0"), "scan mode {mode}");
    }
}

#[test]
fn a_long_disk_id_is_a_string_of_its_own_length() {
    let long = "d".repeat(40);
    let encoded = options(&long, 0, None).marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex_of(&encoded), format!("83a26964d928{}a16d00a163c0", "64".repeat(40)));

    let mut read = NsScannerOptions::default();
    assert!(read.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(read.disk_id, long);
}

#[test]
fn a_cache_is_embedded_at_key_c_by_its_own_codec() {
    let nested = cache("b1", 7);
    let mut expected = bytes_of("83a26964a26431a16d02a163");
    expected.extend_from_slice(&nested.marshal_msg(Vec::new()));
    assert_eq!(options("d1", 2, Some(nested)).marshal_msg(Vec::new()).unwrap(), expected);
}

#[test]
fn marshal_appends_the_message_to_the_bytes_it_was_given() {
    let encoded = options("d1", 1, None).marshal_msg(bytes_of("c102")).unwrap();
    assert_eq!(hex_of(&encoded), "c10283a26964a26431a16d01a163c0");
}

#[test]
fn a_full_option_round_trips_and_leaves_no_bytes() {
    let encoded = options("disk-1", -3, Some(cache("b1", 7))).marshal_msg(Vec::new()).unwrap();
    let mut read = NsScannerOptions::default();
    assert!(read.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((read.disk_id.as_str(), read.scan_mode), ("disk-1", -3));
    let got = read.cache.unwrap();
    assert_eq!((got.info.name.as_str(), got.info.next_cycle), ("b1", 3));
    assert_eq!(got.cache.get("b1").map(|entry| (entry.size, entry.objects)), Some((7, 1)));
}

#[test]
fn the_reader_takes_the_keys_in_any_order() {
    let wire = bytes_of("83a163c0a16d07a26964a26432");
    let mut read = options("untouched", 42, None);
    assert!(read.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((read.disk_id.as_str(), read.scan_mode), ("d2", 7));
    assert!(read.cache.is_none());
}

#[test]
fn a_key_the_message_does_not_know_is_skipped() {
    let wire = bytes_of("84a26964a26433a16d01a17882a16101a162a164a163c0");
    let mut read = NsScannerOptions::default();
    assert!(read.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((read.disk_id.as_str(), read.scan_mode), ("d3", 1));
}

#[test]
fn a_key_that_is_absent_keeps_the_value_the_reader_already_had() {
    let mut read = options("keep", 9, Some(cache("kept", 1)));
    assert!(read.unmarshal_msg(&bytes_of("81a16d05")).unwrap().is_empty());
    assert_eq!((read.disk_id.as_str(), read.scan_mode), ("keep", 5));
    assert_eq!(read.cache.as_deref().unwrap().info.name, "kept");
}

#[test]
fn a_nil_clears_a_pointer_the_reader_already_had() {
    let mut read = options("d1", 1, Some(cache("gone", 1)));
    assert!(read.unmarshal_msg(&bytes_of("83a26964a26431a16d01a163c0")).unwrap().is_empty());
    assert!(read.cache.is_none());
}

#[test]
fn the_bytes_after_the_message_are_handed_back() {
    let mut wire = options("d1", 1, None).marshal_msg(Vec::new()).unwrap();
    wire.extend_from_slice(b"tail");
    let mut read = NsScannerOptions::default();
    assert_eq!(read.unmarshal_msg(&wire).unwrap(), b"tail");
}

#[test]
fn a_message_cut_short_is_an_error_at_every_length() {
    let whole = options("d1", 1, Some(cache("b1", 7))).marshal_msg(Vec::new()).unwrap();
    for cut in 0..whole.len() {
        let mut read = NsScannerOptions::default();
        let error = read.unmarshal_msg(&whole[..cut]).unwrap_err().to_string();
        assert!(error.starts_with("msgp:"), "cut at {cut}: {error}");
    }
}

#[test]
fn a_field_of_the_wrong_type_names_the_field_it_failed_on() {
    let mut read = NsScannerOptions::default();
    assert_eq!(
        read.unmarshal_msg(&bytes_of("83a2696401a16d01a163c0")).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "int" with method for "str" at DiskID"#
    );
    assert_eq!(
        read.unmarshal_msg(&bytes_of("83a26964a0a16da178a163c0")).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "str" with method for "int" at ScanMode"#
    );
    assert_eq!(
        read.unmarshal_msg(&bytes_of("83a26964a0a16d01a16301")).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "int" with method for "map" at Cache"#
    );
}

#[test]
fn an_error_inside_a_nested_message_carries_every_field_path_to_it() {
    let wire = bytes_of("83a26964a0a16d01a16382a4496e666f81a44e616d6501a5436163686580");
    let mut read = NsScannerOptions::default();
    assert_eq!(
        read.unmarshal_msg(&wire).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "int" with method for "str" at Cache/Info/Name"#
    );
}

#[test]
fn a_response_without_payloads_is_a_map_of_two_nils() {
    assert_eq!(response(None, None).marshal_msg(Vec::new()).unwrap(), bytes_of("82a175c0a166c0"));
}

#[test]
fn a_response_embeds_its_entry_and_its_cache() {
    let (update, final_) = (entry(11, 2), cache("b2", 5));
    let mut expected = bytes_of("82a175");
    expected.extend_from_slice(&update.marshal_msg(Vec::new()));
    expected.extend_from_slice(&bytes_of("a166"));
    expected.extend_from_slice(&final_.marshal_msg(Vec::new()));
    assert_eq!(response(Some(update), Some(final_)).marshal_msg(Vec::new()).unwrap(), expected);

    let mut read = NsScannerResp::default();
    let wire = response(Some(entry(11, 2)), Some(cache("b2", 5))).marshal_msg(Vec::new()).unwrap();
    assert!(read.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!((read.update.unwrap().size, read.final_.unwrap().info.name), (11, "b2".to_string()));
}

#[test]
fn a_stream_message_that_carries_one_field_leaves_the_other_as_it_was() {
    let mut read = NsScannerResp::default();
    let mut first = bytes_of("81a175");
    first.extend_from_slice(&entry(3, 1).marshal_msg(Vec::new()));
    let mut second = bytes_of("81a166");
    second.extend_from_slice(&cache("b3", 9).marshal_msg(Vec::new()));

    assert!(read.unmarshal_msg(&first).unwrap().is_empty());
    assert!(read.final_.is_none());
    assert!(read.unmarshal_msg(&second).unwrap().is_empty());
    assert_eq!((read.update.unwrap().size, read.final_.unwrap().info.name), (3, "b3".to_string()));
}

#[test]
fn a_response_field_of_the_wrong_type_names_the_field_it_failed_on() {
    let mut read = NsScannerResp::default();
    assert_eq!(
        read.unmarshal_msg(&bytes_of("82a17501a166c0")).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "int" with method for "map" at Update"#
    );
    assert_eq!(
        read.unmarshal_msg(&bytes_of("82a175c0a16601")).unwrap_err().to_string(),
        r#"msgp: attempted to decode type "int" with method for "map" at Final"#
    );
}