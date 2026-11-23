//! Wire contract of the lock RPC messages: field names, response codes, MessagePack map layout.
use s3lite_dsync::{
    LockArgs, LockResp, RESP_ERR, RESP_LOCK_CONFLICT, RESP_LOCK_NOT_FOUND,
    RESP_LOCK_NOT_INITIALIZED, RESP_OK, lock_args,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn as_map(bytes: &[u8]) -> Value {
    rmp_serde::from_slice::<Value>(bytes).expect("a MessagePack map")
}

#[test]
fn lock_args_encode_all_five_keys_even_when_empty() {
    let lock_args = LockArgs { uid: "u".into(), resources: vec!["r1".into(), "r2".into()], owner: "o".into(), ..Default::default() };
    let wire_json = as_map(&rmp_serde::to_vec_named(&lock_args).unwrap());
    let keys: BTreeSet<&str> = wire_json.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, BTreeSet::from(["UID", "Resources", "Owner", "Source", "Quorum"]));
    assert_eq!(wire_json["Source"], json!(""), "an empty Source is written as an empty string");
    assert_eq!(wire_json["Quorum"], Value::Null, "a missing quorum is written as nil");
    assert_eq!(wire_json["Resources"], json!(["r1", "r2"]));
}

#[test]
fn lock_args_round_trip_with_a_quorum() {
    let lock_args = LockArgs { uid: "u".into(), resources: vec!["r".into()], owner: "o".into(), source: "f.rs:1".into(), quorum: Some(3) };
    let back: LockArgs = rmp_serde::from_slice(&rmp_serde::to_vec_named(&lock_args).unwrap()).unwrap();
    assert_eq!((back.uid, back.resources, back.owner, back.source, back.quorum), ("u".into(), vec!["r".into()], "o".into(), "f.rs:1".into(), Some(3)));
}

#[test]
fn lock_args_from_an_older_peer_without_source_and_quorum_decode_with_defaults() {
    let wire = rmp_serde::to_vec_named(&json!({"UID": "u", "Resources": ["r"], "Owner": "o"})).unwrap();
    let decoded: LockArgs = rmp_serde::from_slice(&wire).unwrap();
    assert_eq!((decoded.source.as_str(), decoded.quorum), ("", None));
}

#[test]
fn lock_resp_and_response_codes_are_stable() {
    assert_eq!([RESP_OK, RESP_LOCK_CONFLICT, RESP_LOCK_NOT_INITIALIZED, RESP_LOCK_NOT_FOUND, RESP_ERR], [0, 1, 2, 3, 4]);
    let lock_resp = LockResp { code: RESP_LOCK_CONFLICT, err: "busy".into() };
    let wire_json = as_map(&rmp_serde::to_vec_named(&lock_resp).unwrap());
    assert_eq!(wire_json, json!({"Code": 1, "Err": "busy"}));
    let back: LockResp = rmp_serde::from_slice(&rmp_serde::to_vec_named(&lock_resp).unwrap()).unwrap();
    assert_eq!((back.code, back.err.as_str()), (1, "busy"));
    assert_eq!(LockResp::default().code, RESP_OK);
}

#[test]
fn lock_args_debug_names_the_request() {
    let lock_args = LockArgs { uid: "uid-9".into(), ..Default::default() };
    assert!(format!("{lock_args:?}").contains("uid-9"));
    assert_eq!(lock_args.uid, "uid-9");
}
