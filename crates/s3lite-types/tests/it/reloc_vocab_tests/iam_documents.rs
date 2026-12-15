use s3lite_types::reloc::iam::{GroupInfo, MappedPolicy, PolicyDoc, default_policy_doc, new_group_info, new_mapped_policy};
use s3lite_time::Timestamp;
use std::collections::HashMap;

#[test]
fn a_group_lists_the_grants_of_its_members_sorted_and_reads_them_back() {
    let first = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let second = Timestamp::from_secs_nanos(1_700_000_100, 0);
    let group = GroupInfo {
        member_grants: HashMap::from([("zed".to_string(), second), ("amy".to_string(), first)]),
        members: vec!["amy".into(), "zed".into()],
        ..new_group_info(Vec::new())
    };
    let json = serde_json::to_string(&group).unwrap();
    assert!(json.find("\"amy\"").unwrap() < json.find("\"zed\"").unwrap(), "map keys are sorted like encoding/json: {json}");
    let back: GroupInfo = serde_json::from_str(&json).unwrap();
    assert_eq!(back.member_grants["amy"], first);
    assert_eq!(back.member_grants["zed"], second);
    assert_eq!(back.members, ["amy", "zed"]);

    let without = serde_json::to_string(&new_group_info(Vec::new())).unwrap();
    assert!(!without.contains("memberGrants"), "no grants, no key");
    let nulls: GroupInfo = serde_json::from_str(r#"{"memberGrants":null,"members":null}"#).unwrap();
    assert!(nulls.member_grants.is_empty() && nulls.members.is_empty(), "the reference writes nil maps and slices as null");
}

#[test]
fn a_policy_document_leaves_out_a_version_it_does_not_have() {
    let versioned = serde_json::to_value(default_policy_doc(Default::default())).unwrap();
    assert_eq!(versioned["Version"], 1);
    let unversioned = serde_json::to_value(PolicyDoc::default()).unwrap();
    assert!(unversioned.get("Version").is_none());
}

#[test]
fn a_mapped_policy_is_a_set_of_distinct_names() {
    let set = new_mapped_policy("readonly,writeonly, ,readonly").policy_set();
    assert_eq!(set.len(), 2);
    assert!(set.contains("readonly") && set.contains("writeonly"));
    assert!(MappedPolicy::default().policy_set().is_empty());
}
