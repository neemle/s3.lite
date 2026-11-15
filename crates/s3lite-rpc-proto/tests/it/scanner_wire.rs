//! Byte-exact wire vectors of the namespace scanner messages. The expected bytes are the Go `msgp` encoding of
//! `nsScannerOptions{id, m, c}` / `nsScannerResp{u, f}` (fixmap header, fixstr keys in struct order, nil = 0xc0), derived
//! from the msgpack specification and the generated `MarshalMsg` of go-src cmd/storage-rest-common_gen.go.
use super::common::{hex, unhex, Payload};
use s3lite_rpc_proto::cmd::{nsScannerOptions, nsScannerResp};

type Opts = nsScannerOptions<Payload>;
type Resp = nsScannerResp<Payload, Payload>;

fn opts(id: &str, mode: isize, cache: Option<i64>) -> Opts {
    nsScannerOptions { DiskID: id.into(), ScanMode: mode, Cache: cache.map(|n| Box::new(Payload { n })) }
}

#[test]
fn options_without_cache_encode_nil() {
    let b = opts("d1", 2, None).MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), "83a26964a26431a16d02a163c0");
}

#[test]
fn options_with_cache_embed_the_nested_message() {
    let b = opts("d1", 2, Some(7)).MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), "83a26964a26431a16d02a16381a16b07");
}

#[test]
fn options_scan_mode_uses_the_smallest_signed_marker() {
    for (mode, want) in [(0, "00"), (-1, "ff"), (-33, "d0df"), (200, "d100c8")] {
        let b = opts("", mode, None).MarshalMsg(Vec::new()).unwrap();
        assert_eq!(hex(&b), format!("83a26964a0a16d{want}a163c0"), "mode {mode}");
    }
}

#[test]
fn response_without_payloads_encodes_two_nils() {
    let b = Resp::default().MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), "82a175c0a166c0");
}

#[test]
fn response_with_both_payloads() {
    let r: Resp = nsScannerResp { Update: Some(Box::new(Payload { n: 1 })), Final: Some(Box::new(Payload { n: -2 })) };
    let b = r.MarshalMsg(Vec::new()).unwrap();
    assert_eq!(hex(&b), "82a17581a16b01a16681a16bfe");
}

#[test]
fn marshal_appends_to_the_given_buffer() {
    let b = opts("", 0, None).MarshalMsg(vec![0xde, 0xad]).unwrap();
    assert_eq!(hex(&b), "dead83a26964a0a16d00a163c0");
}

#[test]
fn options_round_trip_and_leave_no_tail() {
    let src = opts("disk-1", -7, Some(99));
    let b = src.MarshalMsg(Vec::new()).unwrap();
    let mut back = Opts::default();
    let rest = back.UnmarshalMsg(&b).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.DiskID.as_str(), back.ScanMode, back.Cache.map(|c| c.n)), ("disk-1", -7, Some(99)));
}

#[test]
fn response_round_trip_keeps_nil_and_value() {
    let src: Resp = nsScannerResp { Update: None, Final: Some(Box::new(Payload { n: 5 })) };
    let b = src.MarshalMsg(Vec::new()).unwrap();
    let mut back = Resp::default();
    assert!(back.UnmarshalMsg(&b).unwrap().is_empty());
    assert!(back.Update.is_none());
    assert_eq!(back.Final.map(|c| c.n), Some(5));
}

#[test]
fn unmarshal_returns_the_unread_tail() {
    let mut b = opts("x", 1, None).MarshalMsg(Vec::new()).unwrap();
    b.extend_from_slice(&[1, 2, 3]);
    let mut back = Opts::default();
    assert_eq!(back.UnmarshalMsg(&b).unwrap(), &[1, 2, 3]);
}

#[test]
fn unmarshal_accepts_any_key_order_and_skips_unknown_keys() {
    // map(4): "c" nil, "zz" -> array [1], "m" 3, "id" "k"
    let b = unhex("84a163c0a27a7a9101a16d03a26964a16b");
    let mut got = Opts::default();
    assert!(got.UnmarshalMsg(&b).unwrap().is_empty());
    assert_eq!((got.DiskID.as_str(), got.ScanMode, got.Cache.is_none()), ("k", 3, true));
}

#[test]
fn absent_keys_keep_the_previous_value_and_nil_clears_a_pointer() {
    let mut got = opts("keep", 9, Some(1));
    assert!(got.UnmarshalMsg(&unhex("81a163c0")).unwrap().is_empty());
    assert_eq!((got.DiskID.as_str(), got.ScanMode, got.Cache.is_none()), ("keep", 9, true));
}

#[test]
fn serde_names_follow_the_wire_keys() {
    let json = serde_json::to_string(&opts("d", 1, None)).unwrap();
    assert_eq!(json, r#"{"id":"d","m":1,"c":null}"#);
}

#[test]
fn nil_pointers_in_a_response_clear_existing_values() {
    let mut got: Resp = nsScannerResp { Update: Some(Box::new(Payload { n: 3 })), Final: Some(Box::new(Payload { n: 4 })) };
    assert!(got.UnmarshalMsg(&unhex("82a175c0a166c0")).unwrap().is_empty());
    assert!(got.Update.is_none() && got.Final.is_none());
}
