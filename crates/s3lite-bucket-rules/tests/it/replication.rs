//! Replication configuration: AWS-shaped documents, defaults, validation and rule selection.
use super::common::*;
use s3lite_bucket_rules::internal::bucket::replication::*;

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
    ParseConfig(&mut doc.as_bytes())
}

fn opts(name: &str, tags: &str) -> ObjectOpts {
    ObjectOpts { Name: name.into(), UserTags: tags.into(), OpType: ObjectReplicationType, ..Default::default() }
}

#[test]
fn a_target_arn_rule_parses_validates_and_gets_the_documented_defaults() {
    let cfg = parse(&rule("r1", 1, "<Prefix>docs/</Prefix>", "")).unwrap();
    cfg.Validate("src", false).unwrap();
    let r = &cfg.Rules[0];
    assert_eq!((r.ID.as_str(), r.Priority, r.Prefix().as_str()), ("r1", 1, "docs/"));
    assert_eq!(r.Destination.ARN, ARN);
    assert!(r.Destination.TargetArn() && !r.Destination.LegacyArn());
    assert_eq!(r.SourceSelectionCriteria.ReplicaModifications.Status, Enabled, "replica modifications default on");
    assert_eq!(r.DeleteReplication.Status, Disabled, "versioned delete replication defaults off");
    assert_eq!(cfg.GetDestination().ARN, ARN);
}

#[test]
fn the_legacy_role_form_needs_the_role_and_an_aws_destination() {
    let body = "<Role>arn:aws:iam::123456789012:role/replicate</Role><Rule><ID>old</ID><Status>Enabled</Status>\
        <Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>\
        <Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:aws:s3:::dest</Bucket>\
        <StorageClass>STANDARD</StorageClass></Destination></Rule>";
    let cfg = parse(body).unwrap();
    cfg.Validate("src", false).unwrap();
    let d = &cfg.Rules[0].Destination;
    assert_eq!((d.Bucket.as_str(), d.StorageClass.as_str()), ("dest", "STANDARD"));
    assert!(d.LegacyArn());
    let no_role = body.replace("<Role>arn:aws:iam::123456789012:role/replicate</Role>", "");
    assert!(parse(&no_role).unwrap().Validate("src", false).is_err(), "legacy arn without Role");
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
    assert!(parse(&dup).unwrap().Validate("src", false).is_err(), "priorities must be unique");
    let two_fields = rule("a", 1, "<Prefix>a/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag>", "");
    assert!(parse(&two_fields).unwrap().Validate("src", false).is_err(), "prefix and tag together");
    let tag_with_markers = rule("a", 1, "<Tag><Key>k</Key><Value>v</Value></Tag>", "");
    assert!(parse(&tag_with_markers).unwrap().Validate("src", false).is_err(), "tag filter excludes delete markers");
    assert!(parse("").unwrap().Validate("src", false).is_err(), "no rule");
}

#[test]
fn replicating_to_the_same_bucket_is_refused_only_for_same_target() {
    let body = rule("a", 1, "<Prefix></Prefix>", "").replace(ARN, "arn:aws:s3:::src");
    let cfg = parse(&format!("<Role>r</Role>{body}")).unwrap();
    cfg.Validate("src", false).unwrap();
    assert!(cfg.Validate("src", true).is_err());
}

#[test]
fn prefix_and_tag_filters_pick_the_rules_by_priority() {
    let rules = format!(
        "{}{}",
        rule("tagged", 2, "<And><Prefix>docs/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And>", ""),
        rule("plain", 1, "<Prefix>docs/</Prefix>", "")
    );
    let cfg = parse(&rules).unwrap();
    let ids = |o: &ObjectOpts| cfg.FilterActionableRules(o).iter().map(|r| r.ID.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&opts("docs/a", "k=v")), vec!["tagged", "plain"], "both match; the higher priority number first");
    assert_eq!(ids(&opts("docs/a", "k=x")), vec!["plain"]);
    assert_eq!(ids(&opts("other/a", "")), Vec::<String>::new());
    assert_eq!(ids(&opts("", "")), Vec::<String>::new(), "no object name, no rule");
}

#[test]
fn replicate_follows_the_operation_type_and_the_first_enabled_rule() {
    let cfg = parse(&rule("r", 1, "<Prefix>docs/</Prefix>", "")).unwrap();
    assert!(cfg.Replicate(&opts("docs/a", "")));
    assert!(!cfg.Replicate(&opts("img/a", "")));
    let marker = ObjectOpts { OpType: DeleteReplicationType, DeleteMarker: true, ..opts("docs/a", "") };
    assert!(cfg.Replicate(&marker), "delete marker replication is enabled");
    let marker_purge = ObjectOpts { VersionID: "v1".into(), ..marker };
    assert!(cfg.Replicate(&marker_purge), "the purge of a delete marker follows the marker switch");
    let version_purge = ObjectOpts { DeleteMarker: false, ..marker_purge };
    assert!(!cfg.Replicate(&version_purge), "versioned deletes of data versions are off by default");
    let replica = ObjectOpts { Replica: true, ..opts("docs/a", "") };
    assert!(cfg.Replicate(&replica), "replica modifications default on");
}

#[test]
fn a_delete_marker_purge_is_not_replicated_when_markers_are_not() {
    let off = rule("r", 1, "<Prefix></Prefix>", "").replace(
        "<DeleteMarkerReplication><Status>Enabled", "<DeleteMarkerReplication><Status>Disabled");
    let cfg = parse(&off).unwrap();
    let purge = ObjectOpts { OpType: DeleteReplicationType, DeleteMarker: true, VersionID: "v1".into(), ..opts("a", "") };
    assert!(!cfg.Replicate(&purge));
}

#[test]
fn existing_object_replication_is_opt_in() {
    let on = "<ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>";
    let cfg = parse(&rule("r", 1, "<Prefix></Prefix>", on)).unwrap();
    assert_eq!(cfg.HasExistingObjectReplication(ARN), (true, true));
    assert_eq!(cfg.HasExistingObjectReplication("arn:other"), (false, false));
    let off = parse(&rule("r", 1, "<Prefix></Prefix>", "")).unwrap();
    assert_eq!(off.HasExistingObjectReplication(ARN), (true, false));
}

#[test]
fn target_arns_are_deduplicated_and_active_rules_follow_the_prefix() {
    let rules = format!("{}{}", rule("a", 1, "<Prefix>a/</Prefix>", ""), rule("b", 2, "<Prefix>a/b/</Prefix>", ""));
    let cfg = parse(&rules).unwrap();
    assert_eq!(cfg.FilterTargetArns(&opts("a/b/c", "")), vec![ARN.to_string()]);
    assert!(cfg.HasActiveRules("a/", false) && cfg.HasActiveRules("", true));
    assert!(!cfg.HasActiveRules("z/", true));
    assert!(!Config::default().HasActiveRules("", true));
}

#[test]
fn serialization_keeps_the_arn_form_of_the_destination() {
    let cfg = parse(&rule("r1", 1, "<Prefix>docs/</Prefix>", "")).unwrap();
    let xml = quick_xml::se::to_string(&cfg).unwrap();
    assert!(xml.contains(&format!("<Bucket>{ARN}</Bucket>")), "{xml}");
    let again = ParseConfig(&mut xml.as_bytes()).unwrap();
    assert_eq!(again.Rules[0].ExistingObjectReplication.Status, Disabled, "an empty status reads back as Disabled");
    let second = quick_xml::se::to_string(&again).unwrap();
    assert_eq!(quick_xml::se::to_string(&ParseConfig(&mut second.as_bytes()).unwrap()).unwrap(), second, "fixed point");
    assert_eq!(again.Rules[0].Destination, cfg.Rules[0].Destination);
}

#[test]
fn status_vocabulary_and_operation_types() {
    assert_eq!(Completed.String(), "COMPLETED");
    assert!(Pending.String() == "PENDING" && !Failed.Empty() && StatusType::default().Empty());
    assert!(MetadataReplicationType.Valid() && !UnsetReplicationType.Valid());
    assert!(ObjectReplicationType.IsDataReplication() && !DeleteReplicationType.IsDataReplication());
    assert!(VersionPurgePending.Pending() && !VersionPurgeComplete.Pending());
}
