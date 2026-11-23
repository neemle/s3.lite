//! Wire formats of the cache types: the msgp maps of `metacache` and `listPathOptions` (they travel between nodes) and the
//! JSON names of the cache state. Key sets, order, round trips, truncation and corruption.
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::{METACACHE_STREAM_VERSION, metacache, scan_status_marshal_msg, scan_status_unmarshal_msg};
use s3lite_metacache::cmd::metacache::{SCAN_STATE_NONE, SCAN_STATE_SUCCESS};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_testkit::catch_panic;

fn map_keys(bytes: &[u8]) -> Vec<String> {
    let value = rmpv::decode::read_value(&mut &bytes[..]).expect("valid msgp");
    value.as_map().expect("a map").iter().map(|(k, _)| k.as_str().unwrap().to_string()).collect()
}

fn sample() -> Metacache {
    Metacache {
        ended: s3lite_time::Timestamp::from_secs_nanos(1_700_000_300, 0),
        started: s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 5),
        last_handout: s3lite_time::Timestamp::from_secs_nanos(1_700_000_200, 0),
        last_update: s3lite_time::Timestamp::from_secs_nanos(1_700_000_250, 0),
        bucket: "bkt".to_string(),
        filter: "f".to_string(),
        id: "0b7a7c1e".to_string(),
        error: "e".to_string(),
        root: "dir/".to_string(),
        file_not_found: true,
        status: SCAN_STATE_SUCCESS,
        recursive: true,
        data_version: METACACHE_STREAM_VERSION,
    }
}

#[test]
fn the_cache_state_is_a_msgp_map_with_the_documented_keys_in_order() {
    let metacache = sample().marshal_msg(Vec::new()).unwrap();
    assert_eq!(metacache[0], 0x8d, "fixmap of 13");
    assert_eq!(map_keys(&metacache), ["end", "st", "lh", "u", "b", "flt", "id", "err", "root", "fnf", "stat", "rec", "v"]);
}

#[test]
fn the_cache_state_round_trips_through_msgp() {
    let metacache = sample();
    let encoded = metacache.marshal_msg(Vec::new()).unwrap();
    let mut got = Metacache::default();
    let rest = got.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty(), "everything was consumed");
    assert_eq!((got.bucket.as_str(), got.id.as_str(), got.root.as_str(), got.filter.as_str(), got.error.as_str()), ("bkt", "0b7a7c1e", "dir/", "f", "e"));
    assert!(got.file_not_found && got.recursive);
    assert_eq!((got.status, got.data_version), (SCAN_STATE_SUCCESS, 2));
    assert!(got.ended.is_equal(metacache.ended) && got.started.is_equal(metacache.started) && got.last_handout.is_equal(metacache.last_handout) && got.last_update.is_equal(metacache.last_update));
    assert_eq!(got.marshal_msg(Vec::new()).unwrap(), encoded, "a decoded value encodes to the same bytes");
}

#[test]
fn trailing_bytes_after_a_cache_state_are_returned_and_unknown_keys_are_skipped() {
    let mut metacache = sample().marshal_msg(Vec::new()).unwrap();
    metacache.extend_from_slice(b"tail");
    let mut got = Metacache::default();
    assert_eq!(got.unmarshal_msg(&metacache).unwrap(), b"tail");

    // a newer writer adds a key: map of 14 with an extra string entry
    let mut value = rmpv::decode::read_value(&mut &sample().marshal_msg(Vec::new()).unwrap()[..]).unwrap();
    if let rmpv::Value::Map(map) = &mut value {
        map.push((rmpv::Value::from("future"), rmpv::Value::Array(vec![rmpv::Value::from(1), rmpv::Value::from("x")])));
    }
    let mut enc = Vec::new();
    rmpv::encode::write_value(&mut enc, &value).unwrap();
    let mut got = Metacache::default();
    assert!(got.unmarshal_msg(&enc).unwrap().is_empty());
    assert_eq!(got.id, "0b7a7c1e", "known keys still decode");
}

#[test]
fn every_prefix_of_an_encoded_cache_state_is_an_error_and_no_corruption_panics() {
    let metacache = sample().marshal_msg(Vec::new()).unwrap();
    for n in 0..metacache.len() {
        let outcome = catch_panic(|| Metacache::default().unmarshal_msg(&metacache[..n]).is_err());
        assert_eq!(outcome, Ok(true), "prefix of {n} bytes");
    }
    for i in 0..metacache.len() {
        for x in [0x00u8, 0xff, 0xc1, 0xdd] {
            let mut message = metacache.clone();
            message[i] = x;
            let outcome = catch_panic(|| {
                let _ = Metacache::default().unmarshal_msg(&message);
            });
            assert!(outcome.is_ok(), "byte {i} set to {x:#x} panicked");
        }
    }
    // not a map at all
    assert!(Metacache::default().unmarshal_msg(&[0x90]).is_err());
    assert!(Metacache::default().unmarshal_msg(&[]).is_err());
}

#[test]
fn the_scan_status_codec_is_a_msgp_uint8() {
    assert_eq!(scan_status_marshal_msg(&SCAN_STATE_SUCCESS, vec![9]).unwrap(), [9, 2], "appends");
    let mut read_back = SCAN_STATE_NONE;
    assert_eq!(scan_status_unmarshal_msg(&mut read_back, &[2, 7]).unwrap(), [7], "reads one element and returns the rest");
    assert_eq!(read_back, SCAN_STATE_SUCCESS);
    assert!(scan_status_unmarshal_msg(&mut read_back, &[0xc0]).is_err(), "nil is no uint8");
}

#[test]
fn the_cache_state_serializes_to_json_with_the_short_names() {
    let j = serde_json::to_value(sample()).unwrap();
    let mut keys: Vec<&str> = j.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    let mut want = ["end", "st", "lh", "u", "b", "flt", "id", "err", "root", "fnf", "stat", "rec", "v"];
    want.sort();
    assert_eq!(keys, want);
    assert_eq!(j["stat"], 2);
    assert_eq!(j["b"], "bkt");
    let back: Metacache = serde_json::from_value(j).unwrap();
    assert_eq!(back.id, "0b7a7c1e");
}

fn options() -> ListPathOptions {
    ListPathOptions {
        id: "id1".to_string(),
        bucket: "bkt".to_string(),
        base_dir: "d/".to_string(),
        prefix: "d/p".to_string(),
        filter_prefix: "p".to_string(),
        marker: "d/m".to_string(),
        limit: 1000,
        ask_disks: "strict".to_string(),
        incl_deleted: true,
        recursive: false,
        separator: "/".to_string(),
        create: true,
        include_directories: true,
        transient: true,
        versioned: true,
        v1: true,
        stop_disk_at_limit: true,
        pool: 3,
        set: 9,
        ..Default::default()
    }
}

#[test]
fn the_list_options_are_a_msgp_map_with_go_field_names() {
    let list_path_options = options().marshal_msg(Vec::new()).unwrap();
    assert_eq!(list_path_options[..3], [0xde, 0x00, 19], "map16 of 19 entries (the in-memory bucket configuration is not sent)");
    assert_eq!(
        map_keys(&list_path_options),
        [
            "ID", "Bucket", "BaseDir", "Prefix", "FilterPrefix", "Marker", "Limit", "AskDisks", "InclDeleted", "Recursive", "Separator", "Create",
            "IncludeDirectories", "Transient", "Versioned", "V1", "StopDiskAtLimit", "pool", "set"
        ]
    );
}

#[test]
fn the_list_options_round_trip_through_msgp() {
    let list_path_options = options();
    let encoded = list_path_options.marshal_msg(Vec::new()).unwrap();
    let mut got = ListPathOptions::default();
    assert!(got.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!((got.id.as_str(), got.bucket.as_str(), got.base_dir.as_str(), got.prefix.as_str()), ("id1", "bkt", "d/", "d/p"));
    assert_eq!((got.filter_prefix.as_str(), got.marker.as_str(), got.ask_disks.as_str(), got.separator.as_str()), ("p", "d/m", "strict", "/"));
    assert_eq!((got.limit, got.pool, got.set), (1000, 3, 9));
    assert!(got.incl_deleted && !got.recursive && got.create && got.include_directories && got.transient && got.versioned && got.v1 && got.stop_disk_at_limit);
    assert_eq!(got.marshal_msg(Vec::new()).unwrap(), encoded);
}

#[test]
fn every_prefix_of_encoded_list_options_is_an_error_and_no_corruption_panics() {
    let list_path_options = options().marshal_msg(Vec::new()).unwrap();
    for n in 0..list_path_options.len() {
        let outcome = catch_panic(|| ListPathOptions::default().unmarshal_msg(&list_path_options[..n]).is_err());
        assert_eq!(outcome, Ok(true), "prefix of {n} bytes");
    }
    for i in (0..list_path_options.len()).step_by(3) {
        for x in [0x00u8, 0xff, 0xc1] {
            let mut message = list_path_options.clone();
            message[i] = x;
            assert!(catch_panic(|| {
                let _ = ListPathOptions::default().unmarshal_msg(&message);
            })
            .is_ok());
        }
    }
}

#[test]
fn list_options_are_sent_with_the_listing_not_with_its_configuration() {
    // the bucket configuration is `serde(skip)` and not in the msgp map: a received option set has none
    let mut list_path_options = options();
    list_path_options.lifecycle = Some(std::sync::Arc::new(Default::default()));
    let mut got = ListPathOptions::default();
    got.unmarshal_msg(&list_path_options.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert!(got.lifecycle.is_none() && got.versioning.is_none());
    let j = serde_json::to_value(&list_path_options).unwrap();
    assert!(j.get("Lifecycle").is_none());
}

#[test]
fn the_display_of_list_options_is_the_go_percent_sharp_v_stand_in() {
    let list_path_options = options().to_string();
    assert!(list_path_options.starts_with("cmd.listPathOptions{ID:\"id1\", Bucket:\"bkt\""), "{}", list_path_options);
    assert!(list_path_options.ends_with("pool:3, set:9}"), "{}", list_path_options);
}

#[test]
fn an_unknown_key_whose_value_is_cut_is_an_error_for_both_maps() {
    let cut_value = [&[0xa6][..], b"future", &[0xa9, b'x']].concat();
    let mut cache = sample().marshal_msg(Vec::new()).unwrap();
    cache[0] = 0x8e; // fourteen entries: the thirteen known ones and one more
    cache.extend(&cut_value);
    assert!(Metacache::default().unmarshal_msg(&cache).is_err());

    let mut list_options = options().marshal_msg(Vec::new()).unwrap();
    list_options[2] = 20;
    list_options.extend(&cut_value);
    assert!(ListPathOptions::default().unmarshal_msg(&list_options).is_err());
}
