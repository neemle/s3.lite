//! Byte-exact wire vectors of the namespace scanner messages. The expected bytes are the Go `msgp` encoding of
//! `nsScannerOptions{id, m, c}` / `nsScannerResp{u, f}` (fixmap header, fixstr keys in struct order, nil = 0xc0), derived
//! from the msgpack specification and the generated `MarshalMsg` of go-src cmd/storage-rest-common_gen.go.
use super::common::{cache, cache_hex, entry, entry_hex, hex, unhex};
use s3lite_rpc_proto::cmd::{NsScannerOptions, NsScannerResp};

type Opts = NsScannerOptions;
type Resp = NsScannerResp;

fn opts(id: &str, mode: isize, cache_name: Option<&str>) -> Opts {
    NsScannerOptions { disk_id: id.into(), scan_mode: mode, cache: cache_name.map(|n| Box::new(cache(n))) }
}

#[test]
fn options_without_cache_encode_nil() {
    let test_opts = opts("d1", 2, None).marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&test_opts), "83a26964a26431a16d02a163c0");
}

#[test]
fn options_with_cache_embed_the_nested_message() {
    let test_opts = opts("d1", 2, Some("bkt")).marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&test_opts), format!("83a26964a26431a16d02a163{}", cache_hex(&cache("bkt"))));
}

#[test]
fn options_scan_mode_uses_the_smallest_signed_marker() {
    for (mode, want) in [(0, "00"), (-1, "ff"), (-33, "d0df"), (200, "d100c8")] {
        let test_opts = opts("", mode, None).marshal_msg(Vec::new()).unwrap();
        assert_eq!(hex(&test_opts), format!("83a26964a0a16d{want}a163c0"), "mode {mode}");
    }
}

#[test]
fn response_without_payloads_encodes_two_nils() {
    let encoded = Resp::default().marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), "82a175c0a166c0");
}

#[test]
fn response_with_both_payloads() {
    let ns_scanner_resp: Resp = NsScannerResp { update: Some(Box::new(entry(1))), final_: Some(Box::new(cache("f"))) };
    let encoded = ns_scanner_resp.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("82a175{}a166{}", entry_hex(&entry(1)), cache_hex(&cache("f"))));
}

#[test]
fn marshal_appends_to_the_given_buffer() {
    let test_opts = opts("", 0, None).marshal_msg(vec![0xde, 0xad]).unwrap();
    assert_eq!(hex(&test_opts), "dead83a26964a0a16d00a163c0");
}

#[test]
fn options_round_trip_and_leave_no_tail() {
    let source = opts("disk-1", -7, Some("bkt-99"));
    let encoded = source.marshal_msg(Vec::new()).unwrap();
    let mut back = Opts::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.disk_id.as_str(), back.scan_mode, back.cache.map(|cache| cache.info.name)), ("disk-1", -7, Some("bkt-99".to_string())));
}

#[test]
fn response_round_trip_keeps_nil_and_value() {
    let source: Resp = NsScannerResp { update: None, final_: Some(Box::new(cache("five"))) };
    let encoded = source.marshal_msg(Vec::new()).unwrap();
    let mut back = Resp::default();
    assert!(back.unmarshal_msg(&encoded).unwrap().is_empty());
    assert!(back.update.is_none());
    assert_eq!(back.final_.map(|final_entry| final_entry.info.name), Some("five".to_string()));
}

#[test]
fn unmarshal_returns_the_unread_tail() {
    let mut test_opts = opts("x", 1, None).marshal_msg(Vec::new()).unwrap();
    test_opts.extend_from_slice(&[1, 2, 3]);
    let mut back = Opts::default();
    assert_eq!(back.unmarshal_msg(&test_opts).unwrap(), &[1, 2, 3]);
}

#[test]
fn unmarshal_accepts_any_key_order_and_skips_unknown_keys() {
    // map(4): "c" nil, "zz" -> array [1], "m" 3, "id" "k"
    let test_unhex = unhex("84a163c0a27a7a9101a16d03a26964a16b");
    let mut got = Opts::default();
    assert!(got.unmarshal_msg(&test_unhex).unwrap().is_empty());
    assert_eq!((got.disk_id.as_str(), got.scan_mode, got.cache.is_none()), ("k", 3, true));
}

#[test]
fn absent_keys_keep_the_previous_value_and_nil_clears_a_pointer() {
    let mut got = opts("keep", 9, Some("old"));
    assert!(got.unmarshal_msg(&unhex("81a163c0")).unwrap().is_empty());
    assert_eq!((got.disk_id.as_str(), got.scan_mode, got.cache.is_none()), ("keep", 9, true));
}

#[test]
fn serde_names_follow_the_wire_keys() {
    let json = serde_json::to_string(&opts("d", 1, None)).unwrap();
    assert_eq!(json, r#"{"id":"d","m":1,"c":null}"#);
}

#[test]
fn nil_pointers_in_a_response_clear_existing_values() {
    let mut got: Resp = NsScannerResp { update: Some(Box::new(entry(3))), final_: Some(Box::new(cache("four"))) };
    assert!(got.unmarshal_msg(&unhex("82a175c0a166c0")).unwrap().is_empty());
    assert!(got.update.is_none() && got.final_.is_none());
}
