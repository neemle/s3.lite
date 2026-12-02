use super::*;
use crate::internal::http as xhttp;
use std::collections::HashMap;

#[test]
fn the_replication_options_of_a_version_carry_its_metadata_its_tags_and_the_request_flag() {
    let version = ObjectInfo {
        user_defined: HashMap::from([("x-amz-meta-owner".to_string(), "ana".to_string())]),
        user_tags: "team=ops".to_string(),
        replication_status: replication::COMPLETED.clone(),
        ..Default::default()
    };
    let request = ObjectOptions { replication_request: true, ..Default::default() };

    let options = version.get_must_replicate_options(replication::OBJECT_REPLICATION_TYPE, &request);
    assert_eq!(options.meta.get("x-amz-meta-owner").map(String::as_str), Some("ana"), "the user metadata is carried over");
    assert_eq!(options.meta.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("team=ops"), "the tags ride along as a header");
    assert_eq!(options.status, *replication::COMPLETED, "the status recorded on the version is kept");
    assert_eq!(options.op_type, replication::OBJECT_REPLICATION_TYPE);
    assert!(options.replication_request, "a replication request is remembered");
}

#[test]
fn an_untagged_version_adds_no_tagging_header_and_a_plain_request_is_not_a_replication() {
    let options = ObjectInfo::default().get_must_replicate_options(replication::METADATA_REPLICATION_TYPE, &ObjectOptions::default());
    assert!(!options.meta.contains_key(xhttp::AMZ_OBJECT_TAGGING), "no tags, no header");
    assert_eq!(options.status, replication::StatusType::default(), "a version nobody replicated has no status");
    assert_eq!(options.op_type, replication::METADATA_REPLICATION_TYPE);
    assert!(!options.replication_request);
}