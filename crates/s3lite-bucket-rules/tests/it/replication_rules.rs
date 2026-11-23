//! Replication rules: element validation, defaults of the optional elements, rule selection and the small value types.
use crate::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::domain::bucket_rules::replication::{
    ALL_REPLICATION_TYPE, And, COMPLETED, COMPLETED_LEGACY, Config, DELETE_REPLICATION_TYPE,
    DISABLED, DeleteMarkerReplication, DeleteReplication, Destination, ENABLED,
    EXISTING_OBJECT_REPLICATION_TYPE, Error, ExistingObjectReplication, FAILED, Filter,
    HEAL_REPLICATION_TYPE, METADATA_REPLICATION_TYPE, OBJECT_REPLICATION_TYPE, ObjectOpts, PENDING,
    REPLICA, RESYNC_REPLICATION_TYPE, ReplicaModifications, Rule, SourceSelectionCriteria,
    StatusType, Tag, Type, VERSION_PURGE_COMPLETE, VERSION_PURGE_FAILED, VERSION_PURGE_PENDING,
    VersionPurgeStatusType, errorf, parse_config,
};
use s3lite_bucket_rules::internal::bucket::replication::{and, destination, error, filter, rule, tag};
use s3lite_s3client::pkg::tags;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

const ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest";
const OTHER_ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f002:dest2";

fn rule_xml(id: &str, priority: i32, filter: &str, extra: &str) -> String {
    format!(
        "<Rule><ID>{id}</ID><Status>Enabled</Status><Priority>{priority}</Priority>\
         <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>{extra}\
         <Filter>{filter}</Filter><Destination><Bucket>{ARN}</Bucket></Destination></Rule>"
    )
}

fn parse(body: &str) -> anyhow::Result<Config> {
    parse_config(&mut s3_doc("ReplicationConfiguration", body).as_bytes())
}

fn valid_rule() -> Rule {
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

fn opts(name: &str, tags: &str) -> ObjectOpts {
    ObjectOpts { name: name.into(), user_tags: tags.into(), op_type: OBJECT_REPLICATION_TYPE, ..Default::default() }
}

fn ids(config: &Config, object: &ObjectOpts) -> Vec<String> {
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

#[test]
fn a_legacy_role_collapses_the_target_list() {
    let rules = format!("{}{}", rule_xml("a", 1, "<Prefix>a/</Prefix>", ""), rule_xml("b", 2, "<Prefix>b/</Prefix>", ""));
    let config = parse(&format!("<Role>{ARN}</Role>{rules}")).expect("parse");
    assert_eq!(config.filter_target_arns(&opts("a/x", "")), vec![ARN.to_string()]);
    let disabled = Config {
        rules: vec![Rule { status: "Disabled".into(), ..config.rules[0].clone() }],
        role_arn: String::new(),
    };
    assert!(disabled.filter_target_arns(&opts("a/x", "")).is_empty());
}

#[test]
fn several_targets_are_listed_once_each() {
    let second = rule_xml("b", 2, "<Prefix>a/</Prefix>", "").replace(ARN, OTHER_ARN);
    let config = parse(&format!("{}{second}", rule_xml("a", 1, "<Prefix>a/</Prefix>", ""))).expect("parse");
    let mut arns = config.filter_target_arns(&opts("a/x", ""));
    arns.sort();
    assert_eq!(arns, vec![ARN.to_string(), OTHER_ARN.to_string()]);
}

#[test]
fn configuration_level_validation() {
    let many = Config { rules: vec![valid_rule(); 1001], role_arn: String::new() };
    let error = many.ensure_valid("src", false).expect_err("1001 rules");
    assert!(error.to_string().contains("maximum of 1000 rules"), "{error}");
    let two_targets = format!("{}{}", rule_xml("a", 1, "<Prefix>a/</Prefix>", ""), rule_xml("b", 2, "<Prefix>b/</Prefix>", "").replace(ARN, OTHER_ARN));
    let with_role = parse(&format!("<Role>role</Role>{two_targets}")).expect("parse");
    let error = with_role.ensure_valid("src", false).expect_err("a role and two targets");
    assert!(error.to_string().contains("`Role` should be empty"), "{error}");
    let one_target = parse(&format!("<Role>role</Role>{}", rule_xml("a", 1, "<Prefix></Prefix>", ""))).expect("parse");
    one_target.ensure_valid("src", false).expect("a role with one target");
    let legacy = rule_xml("a", 1, "<Prefix></Prefix>", "").replace(ARN, "arn:aws:s3:::dest");
    let no_role = parse(&legacy).expect("parse");
    let error = no_role.ensure_valid("src", false).expect_err("legacy ARN without a role");
    assert!(error.to_string().contains("Missing required parameter `Destination`"), "{error}");
    parse(&format!("<Role>role</Role>{legacy}")).expect("parse").ensure_valid("src", false).expect("legacy ARN with a role");
}

#[test]
fn active_rules_depend_on_the_prefix_and_the_scan_depth() {
    let config = parse(&rule_xml("a", 1, "<Prefix>a/</Prefix>", "")).expect("parse");
    assert!(config.has_active_rules("", false));
    assert!(config.has_active_rules("a/b", false), "below the rule prefix");
    assert!(!config.has_active_rules("b/", false));
    assert!(config.has_active_rules("a", true), "a prefix above the rule prefix, when recursing");
    assert!(config.has_active_rules("a/b/c", true));
    assert!(!config.has_active_rules("z/", true));
    let disabled = Config { rules: vec![Rule { status: "Disabled".into(), ..config.rules[0].clone() }], role_arn: String::new() };
    assert!(!disabled.has_active_rules("", true));
}

#[test]
fn replication_types_know_whether_they_move_data() {
    let types = [
        (OBJECT_REPLICATION_TYPE, true),
        (DELETE_REPLICATION_TYPE, false),
        (METADATA_REPLICATION_TYPE, false),
        (HEAL_REPLICATION_TYPE, true),
        (EXISTING_OBJECT_REPLICATION_TYPE, true),
        (RESYNC_REPLICATION_TYPE, false),
        (ALL_REPLICATION_TYPE, false),
        (Type(0), false),
    ];
    for (replication_type, data) in types {
        assert_eq!(replication_type.is_data_replication(), data, "{replication_type:?}");
    }
}

#[test]
fn statuses_print_their_wire_names() {
    let statuses = [
        (&*PENDING, "PENDING"),
        (&*COMPLETED, "COMPLETED"),
        (&*COMPLETED_LEGACY, "COMPLETE"),
        (&*FAILED, "FAILED"),
        (&*REPLICA, "REPLICA"),
    ];
    for (status, text) in statuses {
        assert_eq!((status.string(), status.to_string(), status.empty()), (text.to_string(), text.to_string(), false));
    }
    assert!(StatusType::default().empty());
    for (status, text, pending) in [
        (&*VERSION_PURGE_PENDING, "PENDING", true),
        (&*VERSION_PURGE_COMPLETE, "COMPLETE", false),
        (&*VERSION_PURGE_FAILED, "FAILED", true),
    ] {
        assert_eq!((status.to_string(), status.pending(), status.empty()), (text.to_string(), pending, false));
    }
    assert!(VersionPurgeStatusType::default().empty() && !VersionPurgeStatusType::default().pending());
}

#[test]
fn destinations_check_their_bucket_and_storage_class() {
    let destination = |bucket: &str, class: &str| Destination { bucket: bucket.into(), storage_class: class.into(), arn: format!("arn:aws:s3:::{bucket}") };
    destination("dest", "").ensure_valid("dest").expect("the bucket matches");
    destination("dest*", "").ensure_valid("dest-1").expect("a wildcard bucket");
    let error = destination("dest", "").ensure_valid("other").expect_err("another bucket");
    assert!(error.to_string().contains("bucket name does not match"), "{error}");
    let error = destination("", "").ensure_valid("dest").expect_err("no bucket");
    assert!(error.to_string().contains("invalid destination"), "{error}");
    for (class, valid) in [("", false), ("STANDARD", false), ("REDUCED_REDUNDANCY", false), ("GLACIER", true)] {
        assert_eq!(destination("", class).is_valid(), valid, "without a bucket only an unknown class passes: {class}");
    }
    assert!(destination("b", "GLACIER").is_valid() && destination("b", "").is_valid());
    assert_eq!(destination("dest", "").to_string(), "arn:aws:s3:::dest");
    assert_eq!(destination("dest", "").string(), "arn:aws:s3:::dest");
}

#[test]
fn destinations_serialize_with_their_storage_class() {
    let with_class = rule_xml("r", 1, "<Prefix></Prefix>", "").replace("</Bucket>", "</Bucket><StorageClass>STANDARD</StorageClass>");
    let config = parse(&with_class).expect("parse");
    let text = quick_xml::se::to_string(&config).expect("serialize");
    assert!(text.contains("<StorageClass>STANDARD</StorageClass>"), "{text}");
    let without = quick_xml::se::to_string(&parse(&rule_xml("r", 1, "<Prefix></Prefix>", "")).expect("parse")).expect("serialize");
    assert!(!without.contains("StorageClass"), "{without}");
    let unknown = rule_xml("r", 1, "<Prefix></Prefix>", "").replace("</Bucket>", "</Bucket><StorageClass>GLACIER</StorageClass>");
    assert!(parse(&unknown).is_err());
}

#[test]
fn the_error_type_keeps_its_message_when_copied() {
    let error = errorf("boom".to_string());
    let typed = error.downcast_ref::<Error>().expect("replication errors are typed");
    assert_eq!(typed.to_string(), "boom");
    assert_eq!(typed.clone().to_string(), "boom");
    let empty = Error { err: None };
    assert_eq!(empty.to_string(), "replication: cause <nil>");
    assert_eq!(empty.clone().to_string(), "replication: cause <nil>");
}

#[test]
fn valid_rules_may_use_every_legal_status() {
    let with_statuses = |status: &str, delete: &str, existing: &str| Rule {
        status: status.into(),
        delete_replication: DeleteReplication { status: delete.into() },
        existing_object_replication: ExistingObjectReplication { status: existing.into() },
        ..valid_rule()
    };
    for (status, delete, existing) in [("Enabled", "Enabled", "Enabled"), ("Disabled", "Disabled", "Disabled")] {
        with_statuses(status, delete, existing).ensure_valid("src", false).expect("legal statuses");
    }
    ExistingObjectReplication { status: "Enabled".into() }.ensure_valid().expect("enabled");
    ExistingObjectReplication { status: "Disabled".into() }.ensure_valid().expect("disabled");
}

#[test]
fn a_plain_configuration_is_valid_and_resyncs_select_by_type_only() {
    let config = parse(&rule_xml("r", 1, "<Prefix>a/</Prefix>", "")).expect("parse");
    config.ensure_valid("src", false).expect("no role needed for a server ARN");
    let everything = ObjectOpts { op_type: ALL_REPLICATION_TYPE, ..opts("", "") };
    assert_eq!(ids(&config, &everything), vec!["r"]);
}

#[test]
fn tags_in_an_and_filter_need_a_key() {
    let filter = Filter {
        and: And { prefix: "p/".into(), tags: vec![Tag { key: String::new(), value: "v".into() }] },
        ..Default::default()
    };
    let error = filter.ensure_valid().expect_err("a tag without a key");
    assert!(error.to_string().contains("TagKey you have provided is invalid"), "{error}");
}

#[test]
fn elements_that_repeat_a_field_are_refused() {
    let repeated = [
        "<DeleteReplication><Status>Enabled</Status><Status>Disabled</Status></DeleteReplication>",
        "<ExistingObjectReplication><Status>Enabled</Status><Status>Disabled</Status></ExistingObjectReplication>",
        "<SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications>         <ReplicaModifications><Status>Disabled</Status></ReplicaModifications></SourceSelectionCriteria>",
    ];
    for extra in repeated {
        assert!(parse(&rule_xml("r", 1, "<Prefix></Prefix>", extra)).is_err(), "{extra}");
    }
    let two_buckets = rule_xml("r", 1, "<Prefix></Prefix>", "").replace("</Bucket>", "</Bucket><Bucket>again</Bucket>");
    assert!(parse(&two_buckets).is_err());
}
