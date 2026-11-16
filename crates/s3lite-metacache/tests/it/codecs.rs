//! Wire formats of the cache types: the msgp maps of `metacache` and `listPathOptions` (they travel between nodes) and the
//! JSON names of the cache state. Key sets, order, round trips, truncation and corruption.
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_testkit::catch_panic;

fn map_keys(b: &[u8]) -> Vec<String> {
    let v = rmpv::decode::read_value(&mut &b[..]).expect("valid msgp");
    v.as_map().expect("a map").iter().map(|(k, _)| k.as_str().unwrap().to_string()).collect()
}

fn sample() -> metacache {
    metacache {
        ended: s3lite_time::Timestamp::from_secs_nanos(1_700_000_300, 0),
        started: s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 5),
        lastHandout: s3lite_time::Timestamp::from_secs_nanos(1_700_000_200, 0),
        lastUpdate: s3lite_time::Timestamp::from_secs_nanos(1_700_000_250, 0),
        bucket: "bkt".to_string(),
        filter: "f".to_string(),
        id: "0b7a7c1e".to_string(),
        error: "e".to_string(),
        root: "dir/".to_string(),
        fileNotFound: true,
        status: scanStateSuccess,
        recursive: true,
        dataVersion: metacacheStreamVersion,
    }
}

#[test]
fn the_cache_state_is_a_msgp_map_with_the_documented_keys_in_order() {
    let b = sample().MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b[0], 0x8d, "fixmap of 13");
    assert_eq!(map_keys(&b), ["end", "st", "lh", "u", "b", "flt", "id", "err", "root", "fnf", "stat", "rec", "v"]);
}

#[test]
fn the_cache_state_round_trips_through_msgp() {
    let m = sample();
    let b = m.MarshalMsg(Vec::new()).unwrap();
    let mut got = metacache::default();
    let rest = got.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty(), "everything was consumed");
    assert_eq!((got.bucket.as_str(), got.id.as_str(), got.root.as_str(), got.filter.as_str(), got.error.as_str()), ("bkt", "0b7a7c1e", "dir/", "f", "e"));
    assert!(got.fileNotFound && got.recursive);
    assert_eq!((got.status, got.dataVersion), (scanStateSuccess, 2));
    assert!(got.ended.is_equal(m.ended) && got.started.is_equal(m.started) && got.lastHandout.is_equal(m.lastHandout) && got.lastUpdate.is_equal(m.lastUpdate));
    assert_eq!(got.MarshalMsg(Vec::new()).unwrap(), b, "a decoded value encodes to the same bytes");
}

#[test]
fn trailing_bytes_after_a_cache_state_are_returned_and_unknown_keys_are_skipped() {
    let mut b = sample().MarshalMsg(Vec::new()).unwrap();
    b.extend_from_slice(b"tail");
    let mut got = metacache::default();
    assert_eq!(got.UnmarshalMsg(&b).unwrap(), b"tail");

    // a newer writer adds a key: map of 14 with an extra string entry
    let mut v = rmpv::decode::read_value(&mut &sample().MarshalMsg(Vec::new()).unwrap()[..]).unwrap();
    if let rmpv::Value::Map(m) = &mut v {
        m.push((rmpv::Value::from("future"), rmpv::Value::Array(vec![rmpv::Value::from(1), rmpv::Value::from("x")])));
    }
    let mut enc = Vec::new();
    rmpv::encode::write_value(&mut enc, &v).unwrap();
    let mut got = metacache::default();
    assert!(got.UnmarshalMsg(&enc).unwrap().is_empty());
    assert_eq!(got.id, "0b7a7c1e", "known keys still decode");
}

#[test]
fn every_prefix_of_an_encoded_cache_state_is_an_error_and_no_corruption_panics() {
    let b = sample().MarshalMsg(Vec::new()).unwrap();
    for n in 0..b.len() {
        let r = catch_panic(|| metacache::default().UnmarshalMsg(&b[..n]).is_err());
        assert_eq!(r, Ok(true), "prefix of {} bytes", n);
    }
    for i in 0..b.len() {
        for x in [0x00u8, 0xff, 0xc1, 0xdd] {
            let mut m = b.clone();
            m[i] = x;
            let r = catch_panic(|| {
                let _ = metacache::default().UnmarshalMsg(&m);
            });
            assert!(r.is_ok(), "byte {} set to {:#x} panicked", i, x);
        }
    }
    // not a map at all
    assert!(metacache::default().UnmarshalMsg(&[0x90]).is_err());
    assert!(metacache::default().UnmarshalMsg(&[]).is_err());
}

#[test]
fn the_scan_status_codec_is_a_msgp_uint8() {
    assert_eq!(scanStatus_MarshalMsg(&scanStateSuccess, vec![9]).unwrap(), [9, 2], "appends");
    let mut s: scanStatus = 0;
    let rest = scanStatus_UnmarshalMsg(&mut s, &[3, 0xaa]).unwrap();
    assert_eq!((s, rest), (scanStateError, &[0xaau8][..]));
    assert!(scanStatus_UnmarshalMsg(&mut s, &[]).is_err());
    assert!(scanStatus_UnmarshalMsg(&mut s, &[0xa1, b'x']).is_err(), "a string is not a status");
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
    let back: metacache = serde_json::from_value(j).unwrap();
    assert_eq!(back.id, "0b7a7c1e");
}

fn options() -> listPathOptions {
    listPathOptions {
        ID: "id1".to_string(),
        Bucket: "bkt".to_string(),
        BaseDir: "d/".to_string(),
        Prefix: "d/p".to_string(),
        FilterPrefix: "p".to_string(),
        Marker: "d/m".to_string(),
        Limit: 1000,
        AskDisks: "strict".to_string(),
        InclDeleted: true,
        Recursive: false,
        Separator: "/".to_string(),
        Create: true,
        IncludeDirectories: true,
        Transient: true,
        Versioned: true,
        V1: true,
        StopDiskAtLimit: true,
        pool: 3,
        set: 9,
        ..Default::default()
    }
}

#[test]
fn the_list_options_are_a_msgp_map_with_go_field_names() {
    let b = options().MarshalMsg(Vec::new()).unwrap();
    assert_eq!(b[..3], [0xde, 0x00, 19], "map16 of 19 entries (the in-memory bucket configuration is not sent)");
    assert_eq!(
        map_keys(&b),
        [
            "ID", "Bucket", "BaseDir", "Prefix", "FilterPrefix", "Marker", "Limit", "AskDisks", "InclDeleted", "Recursive", "Separator", "Create",
            "IncludeDirectories", "Transient", "Versioned", "V1", "StopDiskAtLimit", "pool", "set"
        ]
    );
}

#[test]
fn the_list_options_round_trip_through_msgp() {
    let o = options();
    let b = o.MarshalMsg(Vec::new()).unwrap();
    let mut got = listPathOptions::default();
    assert!(got.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((got.ID.as_str(), got.Bucket.as_str(), got.BaseDir.as_str(), got.Prefix.as_str()), ("id1", "bkt", "d/", "d/p"));
    assert_eq!((got.FilterPrefix.as_str(), got.Marker.as_str(), got.AskDisks.as_str(), got.Separator.as_str()), ("p", "d/m", "strict", "/"));
    assert_eq!((got.Limit, got.pool, got.set), (1000, 3, 9));
    assert!(got.InclDeleted && !got.Recursive && got.Create && got.IncludeDirectories && got.Transient && got.Versioned && got.V1 && got.StopDiskAtLimit);
    assert_eq!(got.MarshalMsg(Vec::new()).unwrap(), b);
}

#[test]
fn every_prefix_of_encoded_list_options_is_an_error_and_no_corruption_panics() {
    let b = options().MarshalMsg(Vec::new()).unwrap();
    for n in 0..b.len() {
        let r = catch_panic(|| listPathOptions::default().UnmarshalMsg(&b[..n]).is_err());
        assert_eq!(r, Ok(true), "prefix of {} bytes", n);
    }
    for i in (0..b.len()).step_by(3) {
        for x in [0x00u8, 0xff, 0xc1] {
            let mut m = b.clone();
            m[i] = x;
            assert!(catch_panic(|| {
                let _ = listPathOptions::default().UnmarshalMsg(&m);
            })
            .is_ok());
        }
    }
}

#[test]
fn list_options_are_sent_with_the_listing_not_with_its_configuration() {
    // the bucket configuration is `serde(skip)` and not in the msgp map: a received option set has none
    let mut o = options();
    o.Lifecycle = Some(std::sync::Arc::new(Default::default()));
    let mut got = listPathOptions::default();
    got.UnmarshalMsg(&o.MarshalMsg(Vec::new()).unwrap()).unwrap();
    assert!(got.Lifecycle.is_none() && got.Versioning.is_none());
    let j = serde_json::to_value(&o).unwrap();
    assert!(j.get("Lifecycle").is_none());
}

#[test]
fn the_display_of_list_options_is_the_go_percent_sharp_v_stand_in() {
    let s = options().to_string();
    assert!(s.starts_with("cmd.listPathOptions{ID:\"id1\", Bucket:\"bkt\""), "{}", s);
    assert!(s.ends_with("pool:3, set:9}"), "{}", s);
}
