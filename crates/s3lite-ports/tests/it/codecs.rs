//! msgp codecs of the option structs and of the healing tracker: byte compatible with the Go build, never a panic on
//! hostile input.
use s3lite_time::Timestamp;
use crate::common::FakeStorage;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::cmd::healing_tracker::{init_healing_tracker, new_healing_tracker};
use s3lite_ports::cmd::object_api_interface::{BucketOptions, ExpirationOptions, MakeBucketOptions, WalkOptions, WALK_VERSIONS_SORT_DESC};
use s3lite_ports::cmd::object_api_interface_gen::{walk_versions_sort_order_marshal_msg, walk_versions_sort_order_unmarshal_msg};
use std::sync::Arc;

#[test]
fn bucket_options_are_a_three_key_map_in_field_order() {
    let bucket_options = BucketOptions { deleted: true, cached: false, no_metadata: true };
    let encoded = bucket_options.marshal_msg(Vec::new()).unwrap();
    let mut want = vec![0x83]; // fixmap(3)
    for (key, value) in [("Deleted", 0xc3u8), ("Cached", 0xc2), ("NoMetadata", 0xc3)] {
        want.push(0xa0 | key.len() as u8);
        want.extend_from_slice(key.as_bytes());
        want.push(value);
    }
    assert_eq!(encoded, want);
    let mut back = BucketOptions::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.deleted, back.cached, back.no_metadata), (true, false, true));
}

#[test]
fn decoders_ignore_unknown_keys_and_keep_absent_ones() {
    // {"Cached": true, "Zzz": 7}  (keys in another order, an unknown key, "Deleted" absent)
    let mut encoded_map = vec![0x82];
    encoded_map.push(0xa6);
    encoded_map.extend_from_slice(b"Cached");
    encoded_map.push(0xc3);
    encoded_map.push(0xa3);
    encoded_map.extend_from_slice(b"Zzz");
    encoded_map.push(0x07);
    encoded_map.extend_from_slice(&[0xde, 0xad]); // trailing bytes are returned, not consumed
    let mut bucket_options = BucketOptions { deleted: true, ..Default::default() };
    let rest = bucket_options.unmarshal_msg(&encoded_map).unwrap();
    assert_eq!(rest, &[0xde, 0xad]);
    assert!(bucket_options.cached && bucket_options.deleted, "an absent key leaves the previous value");
}

fn every_prefix_is_an_error_not_a_panic<T>(full: &[u8], mut decode: impl FnMut(&[u8]) -> bool) {
    for n in 0..full.len() {
        assert!(!decode(&full[..n]), "a {n} byte prefix of {} bytes must not decode", full.len());
    }
    assert!(decode(full));
}

#[test]
fn truncated_input_is_an_error_for_every_option_codec() {
    let bucket_options = BucketOptions { deleted: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<BucketOptions>(&bucket_options, |prefix| BucketOptions::default().unmarshal_msg(prefix).is_ok());

    let make_bucket_options = MakeBucketOptions { lock_enabled: true, force_create: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<MakeBucketOptions>(&make_bucket_options, |prefix| MakeBucketOptions::default().unmarshal_msg(prefix).is_ok());

    let expiration_options = ExpirationOptions { expire: true, checked_all_pools: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<ExpirationOptions>(&expiration_options, |prefix| ExpirationOptions::default().unmarshal_msg(prefix).is_ok());

    let w = WalkOptions { marker: "m".to_string(), limit: 5, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<WalkOptions>(&w, |prefix| WalkOptions::default().unmarshal_msg(prefix).is_ok());
}

#[test]
fn make_bucket_and_expiration_options_round_trip() {
    let make_bucket_options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, force_create: false, created_at: Timestamp::now(), no_lock: true };
    let encoded = make_bucket_options.marshal_msg(Vec::new()).unwrap();
    let mut back = MakeBucketOptions::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.lock_enabled, back.versioning_enabled, back.force_create, back.no_lock), (true, true, false, true));
    assert_eq!(back.created_at, make_bucket_options.created_at);

    let expiration_options = ExpirationOptions { expire: true, checked_all_pools: false, ..Default::default() };
    let encoded = expiration_options.marshal_msg(Vec::new()).unwrap();
    let mut back = ExpirationOptions::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.expire, back.checked_all_pools), (true, false));
}

#[test]
fn walk_options_keep_their_fields_but_not_the_filter_callback() {
    let w = WalkOptions {
        filter: Some(Arc::new(|_| true)),
        marker: "after/this".to_string(),
        latest_only: true,
        ask_disks: "strict".to_string(),
        versions_sort: WALK_VERSIONS_SORT_DESC,
        limit: 25,
    };
    let encoded = w.marshal_msg(Vec::new()).unwrap();
    let mut back = WalkOptions::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.marker.as_str(), back.latest_only, back.ask_disks.as_str(), back.versions_sort, back.limit), ("after/this", true, "strict", WALK_VERSIONS_SORT_DESC, 25));
    assert!(back.filter.is_none(), "a callback cannot cross the wire");
    // the JSON form (used by the admin API) skips it as well
    let json = serde_json::to_string(&w).unwrap();
    assert!(!json.contains("Filter"));
    assert!(json.contains("\"Marker\":\"after/this\""));
}

#[test]
fn the_sort_order_is_a_single_msgp_integer() {
    let order_marshal_msg = walk_versions_sort_order_marshal_msg(&WALK_VERSIONS_SORT_DESC, Vec::new()).unwrap();
    assert_eq!(order_marshal_msg, vec![0x01]);
    let mut order = 0u8;
    assert!(walk_versions_sort_order_unmarshal_msg(&mut order, &order_marshal_msg).unwrap().is_empty());
    assert_eq!(order, WALK_VERSIONS_SORT_DESC);
    assert!(walk_versions_sort_order_unmarshal_msg(&mut order, &[]).is_err());
}

#[test]
fn the_healing_tracker_is_a_29_key_map16_and_round_trips() {
    let storage = Arc::new(FakeStorage::new("/mnt/drive1"));
    let mut healing_tracker = init_healing_tracker(storage, "heal-1", &s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard());
    healing_tracker.update_progress(true, false, 1234);
    healing_tracker.set_queued_buckets(&[]);
    healing_tracker.healed_buckets = vec!["done".to_string()];
    healing_tracker.finished = true;
    let encoded = healing_tracker.marshal_msg(Vec::new()).unwrap();
    assert_eq!(&encoded[..3], &[0xde, 0x00, 29], "map16 with the 29 keys of the Go struct");
    assert_eq!(&encoded[3..6], &[0xa2, b'I', b'D'], "the first key is ID");

    let mut back = new_healing_tracker();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((back.id.as_str(), back.heal_id.as_str(), back.path.as_str()), ("drive-1", "heal-1", "/mnt/drive1"));
    assert_eq!((back.items_healed, back.bytes_done, back.finished), (1, 1234, true));
    assert_eq!(back.healed_buckets, vec!["done"]);
    assert_eq!(back.started, healing_tracker.started);
    assert!(back.disk.is_none(), "the drive handle is never serialized");
}

#[test]
fn healing_tracker_decoding_never_panics_on_prefixes_or_garbage() {
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.id = "x".to_string();
    healing_tracker.queued_buckets = vec!["a".to_string(), "b".to_string()];
    let encoded = healing_tracker.marshal_msg(Vec::new()).unwrap();
    for n in 0..encoded.len() {
        assert!(new_healing_tracker().unmarshal_msg(&encoded[..n]).is_err(), "prefix of {n} bytes");
    }
    for garbage in [&[0xc1u8][..], &[0x90], &[0xa1, b'x'], &[0xde, 0xff, 0xff], &[0x81, 0xa2, b'I', b'D', 0x05]] {
        assert!(new_healing_tracker().unmarshal_msg(garbage).is_err(), "{garbage:?}");
    }
}

/// The encoded map with one more entry: `key` and a one byte value (or none at all when `value` is `None`).
fn with_one_more_key(encoded: &[u8], key: &str, value: Option<u8>) -> Vec<u8> {
    let (count, body) = match encoded[0] {
        header @ 0x80..=0x8f => (usize::from(header & 0x0f), &encoded[1..]),
        0xde => (usize::from(u16::from_be_bytes([encoded[1], encoded[2]])), &encoded[3..]),
        header => panic!("not a map: {header:#x}"),
    };
    let mut out = if count + 1 < 16 { vec![0x80 | (count + 1) as u8] } else { [&[0xde][..], &((count + 1) as u16).to_be_bytes()].concat() };
    out.extend_from_slice(body);
    out.push(0xa0 | key.len() as u8);
    out.extend_from_slice(key.as_bytes());
    out.extend(value);
    out
}

fn assert_unknown_keys_are_skipped_and_broken_ones_rejected(encoded: &[u8], mut decode: impl FnMut(&[u8]) -> bool) {
    assert!(decode(&with_one_more_key(encoded, "Unknown", Some(0x07))), "an unknown key with its value is skipped");
    assert!(!decode(&with_one_more_key(encoded, "Unknown", None)), "an unknown key without a value is an error");
}

#[test]
fn every_codec_skips_the_keys_it_does_not_know() {
    let expiration = ExpirationOptions { expire: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    assert_unknown_keys_are_skipped_and_broken_ones_rejected(&expiration, |bytes| ExpirationOptions::default().unmarshal_msg(bytes).is_ok());
    let make_bucket = MakeBucketOptions { lock_enabled: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    assert_unknown_keys_are_skipped_and_broken_ones_rejected(&make_bucket, |bytes| MakeBucketOptions::default().unmarshal_msg(bytes).is_ok());
    let walk = WalkOptions { limit: 3, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    assert_unknown_keys_are_skipped_and_broken_ones_rejected(&walk, |bytes| WalkOptions::default().unmarshal_msg(bytes).is_ok());
    let tracker = new_healing_tracker().marshal_msg(Vec::new()).unwrap();
    assert_unknown_keys_are_skipped_and_broken_ones_rejected(&tracker, |bytes| new_healing_tracker().unmarshal_msg(bytes).is_ok());
}

/// A one entry map `{key: value}` with the value as the raw bytes `value`.
fn single_entry_map(key: &str, value: &[u8]) -> Vec<u8> {
    let mut out = vec![0x81, 0xa0 | key.len() as u8];
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(value);
    out
}

#[test]
fn a_value_of_the_wrong_type_is_an_error_of_the_field() {
    let a_bool = [0xc3u8];
    let an_int = [0x05u8];
    for key in ["PoolIndex", "SetIndex", "DiskIndex"] {
        let error = new_healing_tracker().unmarshal_msg(&single_entry_map(key, &a_bool)).unwrap_err();
        assert!(error.to_string().contains(key), "{key}: {error}");
    }
    for key in ["Path", "Endpoint"] {
        let error = new_healing_tracker().unmarshal_msg(&single_entry_map(key, &an_int)).unwrap_err();
        assert!(error.to_string().contains(key), "{key}: {error}");
    }
    // an element of the list of healed buckets that is no string
    assert!(new_healing_tracker().unmarshal_msg(&single_entry_map("HealedBuckets", &[0x91, 0x05])).is_err());
    assert!(WalkOptions::default().unmarshal_msg(&single_entry_map("Marker", &an_int)).is_err());
}
