//! Replication configuration: AWS-shaped documents, defaults, validation and rule selection.
use crate::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::domain::bucket_rules::replication::{
    Config, DELETE_REPLICATION_TYPE, DISABLED, OBJECT_REPLICATION_TYPE, ObjectOpts, parse_config,
};
use s3lite_s3client::pkg::tags;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

const ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest";

fn rule(id: &str, priority: u32, filter: &str, extra: &str) -> String {
    format!(
        "<Rule><ID>{id}</ID><Status>Enabled</Status><Priority>{priority}</Priority>\
         <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>{extra}\
         <Filter>{filter}</Filter><Destination><Bucket>{ARN}</Bucket></Destination></Rule>"
    )
}

fn parse(body: &str) -> anyhow::Result<Config> {
    let doc = s3_doc("ReplicationConfiguration", body);
    parse_config(&mut doc.as_bytes())
}

fn opts(name: &str, tags: &str) -> ObjectOpts {
    ObjectOpts { name: name.into(), user_tags: tags.into(), op_type: OBJECT_REPLICATION_TYPE, ..Default::default() }
}

#[test]
fn the_legacy_role_form_needs_the_role_and_an_aws_destination() {
    let body = "<Role>arn:aws:iam::123456789012:role/replicate</Role><Rule><ID>old</ID><Status>Enabled</Status>\
        <Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>\
        <Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:aws:s3:::dest</Bucket>\
        <StorageClass>STANDARD</StorageClass></Destination></Rule>";
    let config = parse(body).unwrap();
    config.ensure_valid("src", false).unwrap();
    let rule = &config.rules[0].destination;
    assert_eq!((rule.bucket.as_str(), rule.storage_class.as_str()), ("dest", "STANDARD"));
    let no_role = body.replace("<Role>arn:aws:iam::123456789012:role/replicate</Role>", "");
    assert!(parse(&no_role).unwrap().ensure_valid("src", false).is_err(), "legacy arn without Role");
}

#[test]
fn a_destination_that_is_neither_an_aws_nor_a_server_arn_is_refused_while_parsing() {
    let bad = rule("r", 1, "<Prefix></Prefix>", "").replace(ARN, "dest-bucket");
    assert!(parse(&bad).is_err());
    let class =
        rule("r", 1, "<Prefix></Prefix>", "").replace("</Bucket>", "</Bucket><StorageClass>GLACIER</StorageClass>");
    assert!(parse(&class).is_err(), "unknown storage class");
}

#[test]
fn validation_covers_priorities_filters_and_counts() {
    let dup = format!("{}{}", rule("a", 1, "<Prefix>a/</Prefix>", ""), rule("b", 1, "<Prefix>b/</Prefix>", ""));
    assert!(parse(&dup).unwrap().ensure_valid("src", false).is_err(), "priorities must be unique");
    let two_fields = rule("a", 1, "<Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag>", "");
    assert!(parse(&two_fields).unwrap().ensure_valid("src", false).is_err(), "prefix and tag together");
    let tag_with_markers = rule("a", 1, "<Tag><Key>k</Key><Value>v</Value></Tag>", "");
    assert!(parse(&tag_with_markers).unwrap().ensure_valid("src", false).is_err(), "tag filter excludes delete markers");
    assert!(parse("").unwrap().ensure_valid("src", false).is_err(), "no rule");
}

#[test]
fn replicating_to_the_same_bucket_is_refused_only_for_same_target() {
    let body = rule("a", 1, "<Prefix></Prefix>", "").replace(ARN, "arn:aws:s3:::src");
    let config = parse(&format!("<Role>r</Role>{body}")).unwrap();
    config.ensure_valid("src", false).unwrap();
    assert!(config.ensure_valid("src", true).is_err());
}

#[test]
fn prefix_and_tag_filters_pick_the_rules_by_priority() {
    let rules = format!(
        "{}{}",
        rule("tagged", 2, "<And><Prefix>docs/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>", ""),
        rule("plain", 1, "<Prefix>docs/</Prefix>", "")
    );
    let config = parse(&rules).unwrap();
    let ids = |object_opts: &ObjectOpts| config.filter_actionable_rules(object_opts).iter().map(|filter_actionable_rule| filter_actionable_rule.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&opts("docs/a", "k=v")), vec!["tagged", "plain"], "both match; the higher priority number first");
    assert_eq!(ids(&opts("docs/a", "k=x")), vec!["plain"]);
    assert_eq!(ids(&opts("other/a", "")), Vec::<String>::new());
    assert_eq!(ids(&opts("", "")), Vec::<String>::new(), "no object name, no rule");
}

#[test]
fn replicate_follows_the_operation_type_and_the_first_enabled_rule() {
    let config = parse(&rule("r", 1, "<Prefix>docs/</Prefix>", "")).unwrap();
    assert!(config.replicate(&opts("docs/a", "")));
    assert!(!config.replicate(&opts("img/a", "")));
    let marker = ObjectOpts { op_type: DELETE_REPLICATION_TYPE, delete_marker: true, ..opts("docs/a", "") };
    assert!(config.replicate(&marker), "delete marker replication is enabled");
    let marker_purge = ObjectOpts { version_id: "v1".into(), ..marker };
    assert!(config.replicate(&marker_purge), "the purge of a delete marker follows the marker switch");
    let version_purge = ObjectOpts { delete_marker: false, ..marker_purge };
    assert!(!config.replicate(&version_purge), "versioned deletes of data versions are off by default");
    let replica = ObjectOpts { replica: true, ..opts("docs/a", "") };
    assert!(config.replicate(&replica), "replica modifications default on");
}

#[test]
fn a_delete_marker_purge_is_not_replicated_when_markers_are_not() {
    let off = rule("r", 1, "<Prefix></Prefix>", "").replace(
        "<DeleteMarkerReplication><Status>Enabled", "<DeleteMarkerReplication><Status>Disabled");
    let config = parse(&off).unwrap();
    let purge = ObjectOpts { op_type: DELETE_REPLICATION_TYPE, delete_marker: true, version_id: "v1".into(), ..opts("a", "") };
    assert!(!config.replicate(&purge));
}

#[test]
fn existing_object_replication_is_opt_in() {
    let on = "<ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>";
    let config = parse(&rule("r", 1, "<Prefix></Prefix>", on)).unwrap();
    assert_eq!(config.has_existing_object_replication(ARN), (true, true));
    assert_eq!(config.has_existing_object_replication("arn:other"), (false, false));
    let off = parse(&rule("r", 1, "<Prefix></Prefix>", "")).unwrap();
    assert_eq!(off.has_existing_object_replication(ARN), (true, false));
}

#[test]
fn target_arns_are_deduplicated_and_active_rules_follow_the_prefix() {
    let rules = format!("{}{}", rule("a", 1, "<Prefix>a/</Prefix>", ""), rule("b", 2, "<Prefix>a/b/</Prefix>", ""));
    let cfg = parse(&rules).unwrap();
    assert_eq!(cfg.filter_target_arns(&opts("a/b/c", "")), vec![ARN.to_string()]);
    assert!(cfg.has_active_rules("a/", false) && cfg.has_active_rules("", true));
    assert!(!cfg.has_active_rules("z/", true));
    assert!(!Config::default().has_active_rules("", true));
}

#[test]
fn serialization_keeps_the_arn_form_of_the_destination() {
    let config = parse(&rule("r1", 1, "<Prefix>docs/</Prefix>", "")).unwrap();
    let xml = quick_xml::se::to_string(&config).unwrap();
    assert!(xml.contains(&format!("<Bucket>{ARN}</Bucket>")), "{xml}");
    let again = parse_config(&mut xml.as_bytes()).unwrap();
    assert_eq!(again.rules[0].existing_object_replication.status, DISABLED, "an empty status reads back as Disabled");
    let second = quick_xml::se::to_string(&again).unwrap();
    assert_eq!(quick_xml::se::to_string(&parse_config(&mut second.as_bytes()).unwrap()).unwrap(), second, "fixed point");
    assert_eq!(again.rules[0].destination, config.rules[0].destination);
}
