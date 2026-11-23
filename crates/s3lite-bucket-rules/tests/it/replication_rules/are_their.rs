use crate::common::*;
use s3lite_bucket_rules::internal::bucket::replication::*;
use crate::replication_rules::constants::{ARN, OTHER_ARN};
use crate::replication_rules::are_validated::{ids, opts, parse, rule_xml, valid_rule};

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
