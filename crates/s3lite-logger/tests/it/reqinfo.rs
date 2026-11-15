//! `ReqInfo`: construction, tags, context transport and the JSON shape.
use crate::common::{ctx, env};
use s3lite_logger::internal::logger::{self as logger, GetReqInfo, KeyVal, NewReqInfo, ReqInfo, ReqInfoPtr, SetReqInfo};
use s3lite_testkit::catch_panic;
use std::sync::Arc;

#[test]
fn new_req_info_fills_the_identity_fields() {
    let r = NewReqInfo("1.1.1.1", "ua", "dep", "rid", "PutObject", "b", "o");
    assert_eq!((r.RemoteHost.as_str(), r.UserAgent.as_str(), r.DeploymentID.as_str()), ("1.1.1.1", "ua", "dep"));
    assert_eq!((r.RequestID.as_str(), r.API.as_str()), ("rid", "PutObject"));
    assert_eq!((r.BucketName.get(), r.ObjectName.get()), ("b".to_string(), "o".to_string()));
    assert!(r.GetTags().is_empty());
}

#[test]
fn append_tags_keeps_duplicates_in_insertion_order() {
    let r = ReqInfo::default();
    r.AppendTags("k", "1");
    r.AppendTags("k", "2");
    let keys: Vec<(String, String)> = r.GetTags().into_iter().map(|t| (t.Key, t.Val)).collect();
    assert_eq!(keys, vec![("k".to_string(), "1".to_string()), ("k".to_string(), "2".to_string())]);
    assert_eq!(r.GetTagsMap().get("k").map(String::as_str), Some("2"), "the map keeps the last value");
}

/// Go's SetTags assigns to a copy of the tag, so setting an existing key silently kept the old value. The Rust port
/// updates the stored tag; this pins the corrected behaviour.
#[test]
fn set_tags_replaces_the_value_of_an_existing_key_without_adding_a_second_tag() {
    let r = ReqInfo::default();
    r.SetTags("pool", "1");
    r.SetTags("set", "9");
    r.SetTags("pool", "2");
    assert_eq!(r.GetTags(), vec![KeyVal { Key: "pool".into(), Val: "2".into() }, KeyVal { Key: "set".into(), Val: "9".into() }]);
}

#[test]
fn populate_tags_map_merges_into_the_given_map() {
    let r = ReqInfo::default();
    r.SetTags("a", "1");
    let mut m = std::collections::HashMap::new();
    m.insert("z".to_string(), "0".to_string());
    r.PopulateTagsMap(Some(&mut m));
    assert_eq!(m.len(), 2);
    assert_eq!(m["a"], "1");
    r.PopulateTagsMap(None); // no-op, must not panic
}

#[test]
fn the_context_carries_the_request_info() {
    let c = SetReqInfo(&ctx(), NewReqInfo("", "", "", "rid", "A", "", ""));
    assert_eq!(GetReqInfo(&c).unwrap().RequestID, "rid");
    // a context without one yields an empty value, never None
    let empty = GetReqInfo(&ctx()).unwrap();
    assert_eq!((empty.RequestID.as_str(), empty.API.as_str()), ("", ""));
}

#[test]
fn the_pointer_forwards_tolerate_a_missing_request_info() {
    let none: Option<Arc<ReqInfo>> = None;
    none.SetTags("a", "1");
    none.AppendTags("a", "1");
    assert!(none.GetTags().is_empty());
    assert!(none.GetTagsMap().is_empty());
    let some = Some(Arc::new(ReqInfo::default()));
    some.SetTags("a", "1");
    assert_eq!(some.GetTagsMap()["a"], "1");
}

#[test]
fn the_setters_write_through_the_shared_pointer() {
    let r = Arc::new(ReqInfo::default());
    let c = SetReqInfo(&ctx(), r.clone());
    let got = GetReqInfo(&c).unwrap();
    got.set_bucket_name("bkt".into());
    got.set_object_name("obj".into());
    got.set_version_id("v1".into());
    got.set_region("eu".into());
    got.set_owner(true);
    assert_eq!((r.BucketName.get(), r.ObjectName.get(), r.VersionID.get()), ("bkt".into(), "obj".into(), "v1".into()));
    assert_eq!(r.Region.get(), "eu");
    assert!(r.Owner.get());
}

#[test]
fn clone_copies_the_tags_instead_of_sharing_them() {
    let r = ReqInfo::default();
    r.SetTags("a", "1");
    let c = r.clone();
    c.SetTags("a", "2");
    c.AppendTags("b", "3");
    assert_eq!(r.GetTagsMap().len(), 1);
    assert_eq!(r.GetTagsMap()["a"], "1");
}

#[test]
fn json_has_the_wire_names_and_omits_empty_optional_fields() {
    let r = NewReqInfo("h", "u", "d", "r", "api", "b", "");
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["RemoteHost"], "h");
    assert_eq!(v["BucketName"], "b");
    assert!(v.get("ObjectName").is_none(), "an empty object name is skipped");
    assert!(v.get("Objects").is_none());
    assert!(v.get("Cred").is_none() && v.get("tags").is_none(), "credentials and tags never serialize");
    let back: ReqInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back.BucketName.get(), "b");
}

#[test]
fn a_panic_while_holding_the_tag_lock_does_not_poison_it() {
    let _e = env();
    let r = ReqInfo::default();
    r.SetTags("a", "1");
    let res = catch_panic(|| {
        let _g = r.Lock();
        panic!("holder failed");
    });
    assert_eq!(res.unwrap_err(), "holder failed");
    r.SetTags("b", "2");
    assert_eq!(r.GetTagsMap().len(), 2);
    let _ = logger::IsQuiet();
}
