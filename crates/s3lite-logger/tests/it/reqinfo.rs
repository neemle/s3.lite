//! `ReqInfo`: construction, tags, context transport and the JSON shape.
use crate::common::{ctx, env};
use s3lite_logger::internal::logger::{get_req_info, KeyVal, new_req_info, RequestOrigin, ReqInfo, ReqInfoPtr, set_req_info};
use s3lite_testkit::catch_panic;
use std::sync::Arc;

#[test]
fn new_req_info_fills_the_identity_fields() {
    let req_info = new_req_info(&RequestOrigin { remote_host: "1.1.1.1", user_agent: "ua", deployment_id: "dep", request_id: "rid", api: "PutObject", ..Default::default() }, "b", "o");
    assert_eq!((req_info.remote_host.as_str(), req_info.user_agent.as_str(), req_info.deployment_id.as_str()), ("1.1.1.1", "ua", "dep"));
    assert_eq!((req_info.request_id.as_str(), req_info.api.as_str()), ("rid", "PutObject"));
    assert_eq!((req_info.bucket_name.get(), req_info.object_name.get()), ("b".to_string(), "o".to_string()));
    assert!(req_info.get_tags().is_empty());
}

#[test]
fn append_tags_keeps_duplicates_in_insertion_order() {
    let req_info = ReqInfo::default();
    req_info.append_tags("k", "1");
    req_info.append_tags("k", "2");
    let keys: Vec<(String, String)> = req_info.get_tags().into_iter().map(|tag| (tag.key, tag.val)).collect();
    assert_eq!(keys, vec![("k".to_string(), "1".to_string()), ("k".to_string(), "2".to_string())]);
    assert_eq!(req_info.get_tags_map().get("k").map(String::as_str), Some("2"), "the map keeps the last value");
}

/// The reference's SetTags assigns to a copy of the tag, so setting an existing key silently kept the old value.
/// The Rust port updates the stored tag; this pins the corrected behaviour.
#[test]
fn set_tags_replaces_the_value_of_an_existing_key_without_adding_a_second_tag() {
    let req_info = ReqInfo::default();
    req_info.set_tags("pool", "1");
    req_info.set_tags("set", "9");
    req_info.set_tags("pool", "2");
    assert_eq!(req_info.get_tags(), vec![KeyVal { key: "pool".into(), val: "2".into() }, KeyVal { key: "set".into(), val: "9".into() }]);
}

#[test]
fn populate_tags_map_merges_into_the_given_map() {
    let req_info = ReqInfo::default();
    req_info.set_tags("a", "1");
    let mut dir = std::collections::HashMap::new();
    dir.insert("z".to_string(), "0".to_string());
    req_info.populate_tags_map(Some(&mut dir));
    assert_eq!(dir.len(), 2);
    assert_eq!(dir["a"], "1");
    req_info.populate_tags_map(None); // no-op, must not panic
}

#[test]
fn the_context_carries_the_request_info() {
    let test_set_req_info = set_req_info(&ctx(), new_req_info(&RequestOrigin { request_id: "rid", api: "A", ..Default::default() }, "", ""));
    assert_eq!(get_req_info(&test_set_req_info).unwrap().request_id, "rid");
    // a context without one yields an empty value, never None
    let empty = get_req_info(&ctx()).unwrap();
    assert_eq!((empty.request_id.as_str(), empty.api.as_str()), ("", ""));
}

#[test]
fn the_pointer_forwards_tolerate_a_missing_request_info() {
    let none: Option<Arc<ReqInfo>> = None;
    none.set_tags("a", "1");
    none.append_tags("a", "1");
    assert!(none.get_tags().is_empty());
    assert!(none.get_tags_map().is_empty());
    let some = Some(Arc::new(ReqInfo::default()));
    some.set_tags("a", "1");
    assert_eq!(some.get_tags_map()["a"], "1");
}

#[test]
fn the_setters_write_through_the_shared_pointer() {
    let dir = Arc::new(ReqInfo::default());
    let test_set_req_info = set_req_info(&ctx(), dir.clone());
    let got = get_req_info(&test_set_req_info).unwrap();
    got.set_bucket_name("bkt".into());
    got.set_object_name("obj".into());
    got.set_version_id("v1".into());
    got.set_region("eu".into());
    got.set_owner(true);
    assert_eq!((dir.bucket_name.get(), dir.object_name.get(), dir.version_id.get()), ("bkt".into(), "obj".into(), "v1".into()));
    assert_eq!(dir.region.get(), "eu");
    assert!(dir.owner.get());
}

#[test]
fn clone_copies_the_tags_instead_of_sharing_them() {
    let req_info = ReqInfo::default();
    req_info.set_tags("a", "1");
    let value = req_info.clone();
    value.set_tags("a", "2");
    value.append_tags("b", "3");
    assert_eq!(req_info.get_tags_map().len(), 1);
    assert_eq!(req_info.get_tags_map()["a"], "1");
}

#[test]
fn json_has_the_wire_names_and_omits_empty_optional_fields() {
    let req_info = new_req_info(&RequestOrigin { remote_host: "h", user_agent: "u", deployment_id: "d", request_id: "r", api: "api", ..Default::default() }, "b", "");
    let value = serde_json::to_value(&req_info).unwrap();
    assert_eq!(value["RemoteHost"], "h");
    assert_eq!(value["BucketName"], "b");
    assert!(value.get("ObjectName").is_none(), "an empty object name is skipped");
    assert!(value.get("Objects").is_none());
    assert!(value.get("Cred").is_none() && value.get("tags").is_none(), "credentials and tags never serialize");
    let back: ReqInfo = serde_json::from_value(value).unwrap();
    assert_eq!(back.bucket_name.get(), "b");
}

#[test]
fn a_panic_while_holding_the_tag_lock_does_not_poison_it() {
    let _e = env();
    let req_info = ReqInfo::default();
    req_info.set_tags("a", "1");
    let res = catch_panic(|| {
        let _g = req_info.lock_exclusive();
        panic!("holder failed");
    });
    assert_eq!(res.unwrap_err(), "holder failed");
    req_info.set_tags("b", "2");
    assert_eq!(req_info.get_tags_map().len(), 2);
}

#[test]
fn a_field_prints_as_its_value_and_the_pointer_forwards_reach_an_existing_info() {
    let info = new_req_info(&RequestOrigin::default(), "bkt", "obj");
    assert_eq!(format!("{:?}", info.bucket_name), "\"bkt\"");
    let some = Some(Arc::new(info));
    some.append_tags("k", "1");
    some.append_tags("k", "2");
    assert_eq!(some.get_tags(), vec![KeyVal { key: "k".into(), val: "1".into() }, KeyVal { key: "k".into(), val: "2".into() }]);
}

#[test]
fn the_credentials_setter_writes_through_the_shared_pointer() {
    let info = Arc::new(ReqInfo::default());
    info.set_cred(s3lite_auth::auth::Credentials { access_key: "AK".into(), ..Default::default() });
    assert_eq!(info.cred.get().access_key, "AK");
}
