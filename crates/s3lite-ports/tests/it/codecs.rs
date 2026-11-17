//! msgp codecs of the option structs and of the healing tracker: byte compatible with the Go build, never a panic on
//! hostile input.
use s3lite_time::Timestamp;
use crate::common::*;
use s3lite_ports::cmd::background_newdisks_heal_ops_gen as _;
use s3lite_ports::cmd::healing_tracker::{initHealingTracker, newHealingTracker};
use s3lite_ports::cmd::object_api_interface::{BucketOptions, ExpirationOptions, MakeBucketOptions, WalkOptions, WalkVersionsSortDesc};
use s3lite_ports::cmd::object_api_interface_gen::{WalkVersionsSortOrder_MarshalMsg, WalkVersionsSortOrder_UnmarshalMsg};
use std::sync::Arc;

#[test]
fn bucket_options_are_a_three_key_map_in_field_order() {
    let o = BucketOptions { Deleted: true, Cached: false, NoMetadata: true };
    let b = o.MarshalMsg(Vec::new()).unwrap();
    let mut want = vec![0x83]; // fixmap(3)
    for (key, val) in [("Deleted", 0xc3u8), ("Cached", 0xc2), ("NoMetadata", 0xc3)] {
        want.push(0xa0 | key.len() as u8);
        want.extend_from_slice(key.as_bytes());
        want.push(val);
    }
    assert_eq!(b, want);
    let mut back = BucketOptions::default();
    let rest = back.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.Deleted, back.Cached, back.NoMetadata), (true, false, true));
}

#[test]
fn decoders_ignore_unknown_keys_and_keep_absent_ones() {
    // {"Cached": true, "Zzz": 7}  (keys in another order, an unknown key, "Deleted" absent)
    let mut b = vec![0x82];
    b.push(0xa6);
    b.extend_from_slice(b"Cached");
    b.push(0xc3);
    b.push(0xa3);
    b.extend_from_slice(b"Zzz");
    b.push(0x07);
    b.extend_from_slice(&[0xde, 0xad]); // trailing bytes are returned, not consumed
    let mut o = BucketOptions { Deleted: true, ..Default::default() };
    let rest = o.UnmarshalMsg(&b).unwrap();
    assert_eq!(rest, &[0xde, 0xad]);
    assert!(o.Cached && o.Deleted, "an absent key leaves the previous value");
}

fn every_prefix_is_an_error_not_a_panic<T>(full: &[u8], mut decode: impl FnMut(&[u8]) -> bool) {
    for n in 0..full.len() {
        assert!(!decode(&full[..n]), "a {n} byte prefix of {} bytes must not decode", full.len());
    }
    assert!(decode(full));
}

#[test]
fn truncated_input_is_an_error_for_every_option_codec() {
    let b = BucketOptions { Deleted: true, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<BucketOptions>(&b, |p| BucketOptions::default().UnmarshalMsg(p).is_ok());

    let m = MakeBucketOptions { LockEnabled: true, ForceCreate: true, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<MakeBucketOptions>(&m, |p| MakeBucketOptions::default().UnmarshalMsg(p).is_ok());

    let e = ExpirationOptions { Expire: true, CheckedAllPools: true, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<ExpirationOptions>(&e, |p| ExpirationOptions::default().UnmarshalMsg(p).is_ok());

    let w = WalkOptions { Marker: "m".to_string(), Limit: 5, ..Default::default() }.MarshalMsg(Vec::new()).unwrap();
    every_prefix_is_an_error_not_a_panic::<WalkOptions>(&w, |p| WalkOptions::default().UnmarshalMsg(p).is_ok());
}

#[test]
fn make_bucket_and_expiration_options_round_trip() {
    let m = MakeBucketOptions { LockEnabled: true, VersioningEnabled: true, ForceCreate: false, CreatedAt: Timestamp::now(), NoLock: true };
    let b = m.MarshalMsg(Vec::new()).unwrap();
    let mut back = MakeBucketOptions::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.LockEnabled, back.VersioningEnabled, back.ForceCreate, back.NoLock), (true, true, false, true));
    assert_eq!(back.CreatedAt, m.CreatedAt);

    let e = ExpirationOptions { Expire: true, CheckedAllPools: false, ..Default::default() };
    let b = e.MarshalMsg(Vec::new()).unwrap();
    let mut back = ExpirationOptions::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.Expire, back.CheckedAllPools), (true, false));
}

#[test]
fn walk_options_keep_their_fields_but_not_the_filter_callback() {
    let w = WalkOptions {
        Filter: Some(Arc::new(|_| true)),
        Marker: "after/this".to_string(),
        LatestOnly: true,
        AskDisks: "strict".to_string(),
        VersionsSort: WalkVersionsSortDesc,
        Limit: 25,
    };
    let b = w.MarshalMsg(Vec::new()).unwrap();
    let mut back = WalkOptions::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.Marker.as_str(), back.LatestOnly, back.AskDisks.as_str(), back.VersionsSort, back.Limit), ("after/this", true, "strict", WalkVersionsSortDesc, 25));
    assert!(back.Filter.is_none(), "a callback cannot cross the wire");
    // the JSON form (used by the admin API) skips it as well
    let json = serde_json::to_string(&w).unwrap();
    assert!(!json.contains("Filter"));
    assert!(json.contains("\"Marker\":\"after/this\""));
}

#[test]
fn the_sort_order_is_a_single_msgp_integer() {
    let b = WalkVersionsSortOrder_MarshalMsg(&WalkVersionsSortDesc, Vec::new()).unwrap();
    assert_eq!(b, vec![0x01]);
    let mut v = 0u8;
    assert!(WalkVersionsSortOrder_UnmarshalMsg(&mut v, &b).unwrap().is_empty());
    assert_eq!(v, WalkVersionsSortDesc);
    assert!(WalkVersionsSortOrder_UnmarshalMsg(&mut v, &[]).is_err());
}

#[test]
fn the_healing_tracker_is_a_29_key_map16_and_round_trips() {
    let d = Arc::new(FakeStorage::new("/mnt/drive1"));
    let mut h = initHealingTracker(d, "heal-1", &s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard());
    h.updateProgress(true, false, 1234);
    h.setQueuedBuckets(&[]);
    h.HealedBuckets = vec!["done".to_string()];
    h.Finished = true;
    let b = h.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(&b[..3], &[0xde, 0x00, 29], "map16 with the 29 keys of the Go struct");
    assert_eq!(&b[3..6], &[0xa2, b'I', b'D'], "the first key is ID");

    let mut back = newHealingTracker();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((back.ID.as_str(), back.HealID.as_str(), back.Path.as_str()), ("drive-1", "heal-1", "/mnt/drive1"));
    assert_eq!((back.ItemsHealed, back.BytesDone, back.Finished), (1, 1234, true));
    assert_eq!(back.HealedBuckets, vec!["done"]);
    assert_eq!(back.Started, h.Started);
    assert!(back.disk.is_none(), "the drive handle is never serialized");
}

#[test]
fn healing_tracker_decoding_never_panics_on_prefixes_or_garbage() {
    let mut h = newHealingTracker();
    h.ID = "x".to_string();
    h.QueuedBuckets = vec!["a".to_string(), "b".to_string()];
    let b = h.MarshalMsg(Vec::new()).unwrap();
    for n in 0..b.len() {
        assert!(newHealingTracker().UnmarshalMsg(&b[..n]).is_err(), "prefix of {n} bytes");
    }
    for garbage in [&[0xc1u8][..], &[0x90], &[0xa1, b'x'], &[0xde, 0xff, 0xff], &[0x81, 0xa2, b'I', b'D', 0x05]] {
        assert!(newHealingTracker().UnmarshalMsg(garbage).is_err(), "{garbage:?}");
    }
}
