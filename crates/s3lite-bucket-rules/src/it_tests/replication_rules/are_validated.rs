use crate::it_tests::common::*;
use crate::internal::bucket::replication::*;
use crate::it_tests::replication_rules::constants::{ARN, OTHER_ARN};

pub(super) fn rule_xml(id: &str, priority: i32, filter: &str, extra: &str) -> String {
    format!(
        "<Rule><ID>{id}</ID><Status>Enabled</Status><Priority>{priority}</Priority>\
         <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>{extra}\
         <Filter>{filter}</Filter><Destination><Bucket>{ARN}</Bucket></Destination></Rule>"
    )
}

pub(super) fn parse(body: &str) -> anyhow::Result<Config> {
    parse_config(&mut s3_doc("ReplicationConfiguration", body).as_bytes())
}

pub(super) fn valid_rule() -> Rule {
    parse(&rule_xml("r", 1, "<Prefix></Prefix>", "")).expect("a valid document").rules.remove(0)
}

fn refused(rule: &Rule, needle: &str) {
    let error = rule.ensure_valid("src", false).expect_err(needle);
    assert!(error.to_string().contains(needle), "{needle}: {error}");
}

#[test]
fn rule_elements_are_validated() {
    assert_basic_elements_are_validated();
    assert_delete_statuses_are_validated();
    assert_existing_and_replica_statuses_are_validated();
    assert_tag_filter_is_validated();
    assert_same_target_is_validated();
}

fn assert_basic_elements_are_validated() {
    valid_rule().ensure_valid("src", false).expect("the base rule is valid");
    refused(&Rule { id: "x".repeat(256), ..valid_rule() }, "ID must be less than 255 characters");
    refused(&Rule { status: String::new(), ..valid_rule() }, "Status should not be empty");
    refused(&Rule { status: "Maybe".into(), ..valid_rule() }, "Status must be set to either Enabled or Disabled");
    refused(&Rule { priority: -1, ..valid_rule() }, "Priority must be specified");
}

fn assert_delete_statuses_are_validated() {
    refused(
        &Rule { delete_marker_replication: DeleteMarkerReplication { status: String::new() }, ..valid_rule() },
        "DeleteMarkerReplication must be specified",
    );
    refused(
        &Rule { delete_marker_replication: DeleteMarkerReplication { status: "Maybe".into() }, ..valid_rule() },
        "Delete marker replication status is invalid",
    );
    refused(
        &Rule { delete_replication: DeleteReplication { status: String::new() }, ..valid_rule() },
        "Delete replication must be specified",
    );
    refused(
        &Rule { delete_replication: DeleteReplication { status: "Maybe".into() }, ..valid_rule() },
        "Delete replication is either enable|disable",
    );
}

fn assert_existing_and_replica_statuses_are_validated() {
    refused(
        &Rule { existing_object_replication: ExistingObjectReplication { status: "Maybe".into() }, ..valid_rule() },
        "Existing object replication status is invalid",
    );
    refused(
        &Rule {
            source_selection_criteria: SourceSelectionCriteria { replica_modifications: ReplicaModifications { status: "Maybe".into() } },
            ..valid_rule()
        },
        "Invalid ReplicaModification status",
    );
}

fn assert_tag_filter_is_validated() {
    let tagged = Rule {
        filter: Filter { tag: Tag { key: "k".into(), value: "v".into() }, ..Default::default() },
        delete_marker_replication: DeleteMarkerReplication { status: "Enabled".into() },
        ..valid_rule()
    };
    refused(&tagged, "not supported if any Tag filter is specified");
    let tagged_without_markers = Rule { delete_marker_replication: DeleteMarkerReplication { status: "Disabled".into() }, ..tagged };
    tagged_without_markers.ensure_valid("src", false).expect("a tag filter is fine while delete markers are not replicated");
}

fn assert_same_target_is_validated() {
    let same_bucket = Rule { destination: Destination { bucket: "src".into(), ..Default::default() }, ..valid_rule() };
    let error = same_bucket.ensure_valid("src", true).expect_err("same target");
    assert!(error.to_string().contains("cannot be the same as the source bucket"), "{error}");
    same_bucket.ensure_valid("src", false).expect("only a same-target replication objects to it");
}

#[test]
fn optional_elements_default_when_missing_or_empty() {
    let extras = "<DeleteReplication><Status></Status></DeleteReplication>\
                  <ExistingObjectReplication><Status></Status></ExistingObjectReplication>\
                  <SourceSelectionCriteria><ReplicaModifications><Status></Status></ReplicaModifications></SourceSelectionCriteria>";
    let explicit = parse(&rule_xml("r", 1, "<Prefix></Prefix>", extras)).expect("parse").rules.remove(0);
    assert_eq!(explicit.delete_replication.status, DISABLED);
    assert_eq!(explicit.existing_object_replication.status, DISABLED);
    assert_eq!(explicit.source_selection_criteria.replica_modifications.status, ENABLED);
    let missing = valid_rule();
    assert_eq!(missing.delete_replication.status, DISABLED);
    assert_eq!(missing.source_selection_criteria.replica_modifications.status, ENABLED);
    let set = "<DeleteReplication><Status>Enabled</Status></DeleteReplication>\
               <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>\
               <SourceSelectionCriteria><ReplicaModifications><Status>Disabled</Status></ReplicaModifications></SourceSelectionCriteria>";
    let configured = parse(&rule_xml("r", 1, "<Prefix></Prefix>", set)).expect("parse").rules.remove(0);
    assert_eq!(
        (
            configured.delete_replication.status.as_str(),
            configured.existing_object_replication.status.as_str(),
            configured.source_selection_criteria.replica_modifications.status.as_str()
        ),
        ("Enabled", "Enabled", "Disabled")
    );
}

#[test]
fn blank_and_default_optional_elements_validate_as_documented() {
    assert!(DeleteMarkerReplication::default().is_blank() && DeleteReplication::default().is_blank());
    assert!(ExistingObjectReplication::default().is_blank());
    ExistingObjectReplication::default().ensure_valid().expect("an absent existing-object element is fine");
    SourceSelectionCriteria::default().ensure_valid().expect("absent criteria are fine");
    assert!(!SourceSelectionCriteria::default().is_valid());
    let valid = SourceSelectionCriteria { replica_modifications: ReplicaModifications { status: "Disabled".into() } };
    assert!(valid.is_valid());
    valid.ensure_valid().expect("a Disabled switch is valid");
}

#[test]
fn source_selection_criteria_serialize_only_when_valid() {
    let enabled = SourceSelectionCriteria { replica_modifications: ReplicaModifications { status: "Enabled".into() } };
    let text = quick_xml::se::to_string(&enabled).expect("serialize");
    assert!(text.contains("<ReplicaModifications><Status>Enabled</Status></ReplicaModifications>"), "{text}");
    let empty = quick_xml::se::to_string(&SourceSelectionCriteria::default()).expect("serialize");
    assert!(!empty.contains("ReplicaModifications"), "{empty}");
}

#[test]
fn filters_are_validated() {
    let tag = |key: &str, value: &str| Tag { key: key.into(), value: value.into() };
    let and = And { prefix: "p/".into(), tags: vec![tag("a", "1"), tag("b", "2")] };
    let cases: Vec<(Filter, &str)> = vec![
        (Filter { prefix: "x".into(), and: and.clone(), ..Default::default() }, "exactly one of Prefix, Tag, or And"),
        (Filter { tag: tag("k", "v"), and: and.clone(), ..Default::default() }, "exactly one of Prefix, Tag, or And"),
        (Filter { prefix: "x".into(), tag: tag("k", "v"), ..Default::default() }, "exactly one of Prefix, Tag, or And"),
        (Filter { and: And { tags: vec![tag("a", "1"), tag("a", "2")], ..Default::default() }, ..Default::default() }, "Duplicate Tag Keys"),
        (Filter { and: And { tags: vec![tag(&"k".repeat(129), "1")], ..Default::default() }, ..Default::default() }, "TagKey you have provided is invalid"),
        (Filter { tag: tag("k", &"v".repeat(257)), ..Default::default() }, "TagValue you have provided is invalid"),
    ];
    for (filter, needle) in cases {
        let error = filter.ensure_valid().expect_err(needle);
        assert!(error.to_string().contains(needle), "{needle}: {error}");
    }
    for allowed in [
        Filter::default(),
        Filter { prefix: "x".into(), ..Default::default() },
        Filter { tag: tag("k", "v"), ..Default::default() },
        Filter { and, ..Default::default() },
    ] {
        allowed.ensure_valid().expect("a valid filter");
    }
    assert!(Filter::default().is_blank());
    assert!(!Filter { prefix: "x".into(), ..Default::default() }.is_blank());
    assert!(!Filter { tag: tag("k", "v"), ..Default::default() }.is_blank());
    assert!(!Filter { and: And { prefix: "p".into(), ..Default::default() }, ..Default::default() }.is_blank());
    assert_eq!(tag("k", "v").to_string(), "k=v");
    assert!(tag("", "v").is_blank() && !tag("k", "").is_blank());
}

#[test]
fn filters_serialize_the_one_predicate_they_carry() {
    let body = |filter: &str| {
        let config = parse(&rule_xml("r", 1, filter, "")).expect("parse");
        quick_xml::se::to_string(&config).expect("serialize")
    };
    assert!(body("<Prefix>p/</Prefix>").contains("<Filter><Prefix>p/</Prefix></Filter>"));
    assert!(body("<Tag><Key>k</Key><Value>v</Value></Tag>").contains("<Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter>"));
    assert!(body("<And><Prefix>p/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>").contains("<And><Prefix>p/</Prefix>"));
}

pub(super) fn opts(name: &str, tags: &str) -> ObjectOpts {
    ObjectOpts { name: name.into(), user_tags: tags.into(), op_type: OBJECT_REPLICATION_TYPE, ..Default::default() }
}

pub(super) fn ids(config: &Config, object: &ObjectOpts) -> Vec<String> {
    config.filter_actionable_rules(object).iter().map(|rule| rule.id.clone()).collect()
}

#[test]
fn tag_filters_need_a_matching_tag_on_the_object() {
    let body = rule_xml("t", 1, "<Tag><Key>k</Key><Value>v</Value></Tag>", "");
    let config = parse(&body).expect("parse");
    assert_eq!(ids(&config, &opts("a", "k=v&other=1")), vec!["t"]);
    assert!(ids(&config, &opts("a", "")).is_empty(), "the object has no tags");
    assert!(ids(&config, &opts("a", "k=x")).is_empty(), "another value");
    let eleven = (0..11).map(|index| format!("k{index}=v")).collect::<Vec<_>>().join("&");
    for malformed in [format!("{}=v", "k".repeat(300)), "k=%zz".to_string(), eleven] {
        assert!(ids(&config, &opts("a", &malformed)).is_empty(), "{malformed}: tags that are no tags");
    }
    let no_tags = parse(&rule_xml("p", 1, "<Prefix>a</Prefix>", "")).expect("parse");
    assert_eq!(ids(&no_tags, &opts("a", "")), vec!["p"]);
}

#[test]
fn disabled_rules_and_resync_operations_select_rules_differently() {
    let disabled = rule_xml("off", 1, "<Prefix>a/</Prefix>", "").replace("<Status>Enabled</Status><Priority>", "<Status>Disabled</Status><Priority>");
    let config = parse(&format!("{disabled}{}", rule_xml("on", 2, "<Prefix>b/</Prefix>", ""))).expect("parse");
    assert!(ids(&config, &opts("a/x", "")).is_empty(), "a disabled rule never applies");
    assert_eq!(ids(&config, &opts("b/x", "")), vec!["on"]);
    let resync = ObjectOpts { op_type: RESYNC_REPLICATION_TYPE, ..opts("", "") };
    assert_eq!(ids(&config, &resync), vec!["on"], "a resync ignores the object and its prefix filters, not the status");
    let everything = ObjectOpts { op_type: ALL_REPLICATION_TYPE, ..opts("zzz", "") };
    assert_eq!(ids(&config, &everything), vec!["on"]);
}

#[test]
fn rules_can_be_restricted_to_one_target() {
    let config = parse(&rule_xml("r", 1, "<Prefix></Prefix>", "")).expect("parse");
    let to = |arn: &str| ObjectOpts { target_arn: arn.into(), ..opts("a", "") };
    assert_eq!(ids(&config, &to(ARN)), vec!["r"]);
    assert!(ids(&config, &to(OTHER_ARN)).is_empty());
    let with_role = parse(&format!("<Role>{OTHER_ARN}</Role>{}", rule_xml("r", 1, "<Prefix></Prefix>", ""))).expect("parse");
    assert_eq!(ids(&with_role, &to(OTHER_ARN)), vec!["r"], "the legacy role names the target");
    assert_eq!(with_role.filter_target_arns(&opts("a", "")), vec![OTHER_ARN.to_string()], "the role replaces the destination ARNs");
    assert_eq!(with_role.has_existing_object_replication(OTHER_ARN), (true, false));
}

#[test]
fn existing_objects_are_only_replicated_by_rules_that_ask_for_it() {
    let on = "<ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>";
    let declined = "<ExistingObjectReplication><Status>Disabled</Status></ExistingObjectReplication>";
    let off = parse(&rule_xml("off", 1, "<Prefix></Prefix>", declined)).expect("parse");
    let wanted = parse(&rule_xml("on", 1, "<Prefix></Prefix>", on)).expect("parse");
    let existing = ObjectOpts { existing_object: true, ..opts("a", "") };
    assert!(ids(&off, &existing).is_empty());
    assert!(!off.replicate(&existing));
    assert_eq!(ids(&wanted, &existing), vec!["on"]);
    assert!(wanted.replicate(&existing));
}

#[test]
fn replicas_follow_the_replica_modification_switch() {
    let switched_off = "<SourceSelectionCriteria><ReplicaModifications><Status>Disabled</Status></ReplicaModifications></SourceSelectionCriteria>";
    let replica = ObjectOpts { replica: true, ..opts("a", "") };
    let config = parse(&rule_xml("r", 1, "<Prefix></Prefix>", switched_off)).expect("parse");
    assert!(!config.replicate(&replica));
    assert!(config.replicate(&opts("a", "")), "objects that are no replicas are always replicated");
}
