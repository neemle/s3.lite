//! `pkg::replication`: rule add / edit / remove semantics and XML shape.
use s3lite_s3client::replication::*;

fn opts(id: &str, priority: &str) -> Options {
    Options { ID: id.into(), Priority: priority.into(), DestBucket: "arn:aws:s3:::dst".into(), RoleArn: "arn:role".into(), ..Default::default() }
}

#[test]
fn add_rule_fills_defaults_and_role() {
    let mut cfg = NewConfig();
    cfg.AddRule(&opts("r1", "1")).unwrap();
    assert_eq!(cfg.Role, "arn:role");
    let r = &cfg.Rules[0];
    assert_eq!((r.ID.as_str(), r.Priority, r.Status.as_str()), ("r1", 1, Enabled));
    assert_eq!(r.Destination.Bucket, "arn:aws:s3:::dst");
    assert_eq!(r.DeleteMarkerReplication.Status, Disabled);
    assert_eq!(r.DeleteReplication.Status, Disabled);
    assert_eq!(r.ExistingObjectReplication.Status, Disabled);
    assert_eq!(r.SourceSelectionCriteria.ReplicaModifications.Status, Enabled);
    // generated id when none is given; a second rule does not overwrite the role
    cfg.AddRule(&Options { RoleArn: "other".into(), ..opts("", "2") }).unwrap();
    assert_eq!(cfg.Role, "arn:role");
    assert_eq!(cfg.Rules[1].ID.len(), 36);
}

#[test]
fn add_rule_rejects_bad_input() {
    let mut cfg = NewConfig();
    assert_eq!(cfg.AddRule(&opts("r", "x")).unwrap_err().to_string(), "invalid priority");
    assert!(cfg.AddRule(&Options { DestBucket: String::new(), ..opts("r", "1") }).is_err());
    assert!(cfg.AddRule(&Options { RuleStatus: "bogus".into(), ..opts("r", "1") }).is_err());
    cfg.AddRule(&opts("r", "1")).unwrap();
    assert_eq!(cfg.AddRule(&opts("r", "2")).unwrap_err().to_string(), "a rule exists with this ID");
    assert_eq!(cfg.AddRule(&opts("s", "1")).unwrap_err().to_string(), "a rule exists with this priority");
    assert!(cfg.AddRule(&Options { ReplicateDeletes: "maybe".into(), ..opts("t", "3") }).is_err());
    assert_eq!(cfg.Rules.len(), 1);
}

#[test]
fn filters_follow_prefix_and_tag_combinations() {
    let mut cfg = NewConfig();
    cfg.AddRule(&Options { Prefix: "p/".into(), ..opts("prefix", "1") }).unwrap();
    assert_eq!(cfg.Rules[0].Filter.Prefix, "p/");
    cfg.AddRule(&Options { TagString: "a=1".into(), ..opts("onetag", "2") }).unwrap();
    assert_eq!(cfg.Rules[1].Filter.Tag, Tag { Key: "a".into(), Value: "1".into() });
    cfg.AddRule(&Options { TagString: "a=1&b=2".into(), ..opts("twotags", "3") }).unwrap();
    assert_eq!(cfg.Rules[2].Filter.And.Tags.len(), 2);
    cfg.AddRule(&Options { Prefix: "p/".into(), TagString: "a=1".into(), ..opts("both", "4") }).unwrap();
    assert_eq!(cfg.Rules[3].Filter.And.Prefix, "p/");
    assert!(Options::default().Tags().unwrap().is_empty());
    assert!(Tag::default().IsEmpty());
    assert!(And::default().isEmpty());
}

#[test]
fn toggles_map_enable_disable_words() {
    let mut cfg = NewConfig();
    let o = Options {
        ReplicateDeletes: "enable".into(),
        ReplicateDeleteMarkers: "Enabled".into(),
        ReplicaSync: "disable".into(),
        ExistingObjectReplicate: "DISABLED".into(),
        StorageClass: "STANDARD".into(),
        RuleStatus: "disable".into(),
        ..opts("t", "1")
    };
    cfg.AddRule(&o).unwrap();
    let r = &cfg.Rules[0];
    assert_eq!(r.Status, Disabled);
    assert_eq!(r.DeleteReplication.Status, Enabled);
    assert_eq!(r.DeleteMarkerReplication.Status, Enabled);
    assert_eq!(r.SourceSelectionCriteria.ReplicaModifications.Status, Disabled);
    assert_eq!(r.ExistingObjectReplication.Status, Disabled);
    assert_eq!(r.Destination.StorageClass, "STANDARD");
}

#[test]
fn edit_rule_changes_only_what_is_given() {
    let mut cfg = NewConfig();
    cfg.AddRule(&opts("a", "1")).unwrap();
    cfg.AddRule(&opts("b", "2")).unwrap();
    assert_eq!(cfg.EditRule(&Options::default()).unwrap_err().to_string(), "rule ID missing");
    assert!(cfg.EditRule(&Options { ID: "zzz".into(), ..Default::default() }).unwrap_err().to_string().contains("not found"));
    assert_eq!(cfg.EditRule(&Options { ID: "a".into(), Priority: "2".into(), ..Default::default() }).unwrap_err().to_string(), "a rule exists with this priority");
    assert!(cfg.EditRule(&Options { ID: "a".into(), Priority: "q".into(), ..Default::default() }).is_err());
    cfg.EditRule(&Options {
        ID: "a".into(),
        Priority: "5".into(),
        RuleStatus: "disable".into(),
        DestBucket: "arn:aws:s3:::other".into(),
        IsSCSet: true,
        StorageClass: "RRS".into(),
        Prefix: "x/".into(),
        ReplicateDeletes: "enable".into(),
        ..Default::default()
    })
    .unwrap();
    let a = &cfg.Rules[0];
    assert_eq!((a.Priority, a.Status.as_str()), (5, Disabled));
    assert_eq!(a.Destination.Bucket, "arn:aws:s3:::other");
    assert_eq!(a.Destination.StorageClass, "RRS");
    assert_eq!(a.Filter.Prefix, "x/");
    assert_eq!(a.DeleteReplication.Status, Enabled);
    // a no-op edit keeps the rule
    let before = cfg.Rules[1].clone();
    cfg.EditRule(&Options { ID: "b".into(), ..Default::default() }).unwrap();
    assert_eq!(cfg.Rules[1], before);
    cfg.EditRule(&Options { ID: "b".into(), IsTagSet: true, TagString: "k=v".into(), ..Default::default() }).unwrap();
    assert_eq!(cfg.Rules[1].Filter.Tag.Key, "k");
}

#[test]
fn remove_rule_clears_role_with_the_last_rule() {
    let mut cfg = NewConfig();
    cfg.AddRule(&opts("a", "1")).unwrap();
    cfg.AddRule(&opts("b", "2")).unwrap();
    assert_eq!(cfg.RemoveRule(&Options::default()).unwrap_err().to_string(), "rule ID missing");
    assert_eq!(cfg.RemoveRule(&Options { ID: "q".into(), ..Default::default() }).unwrap_err().to_string(), "rule with given ID not found");
    cfg.RemoveRule(&Options { ID: "a".into(), ..Default::default() }).unwrap();
    assert_eq!(cfg.Role, "arn:role");
    cfg.RemoveRule(&Options { ID: "b".into(), ..Default::default() }).unwrap();
    assert!(cfg.Rules.is_empty());
    assert_eq!(cfg.Role, "");
}

#[test]
fn metric_names_and_option_types() {
    assert_eq!(MetricName::from("x").to_string(), "x");
    assert_eq!(MetricName::from("y".to_string()), MetricName::from(&"y".to_string()));
    assert_eq!(serde_json::to_string(&MetricName::from(Total)).unwrap(), "\"Total\"");
    assert_ne!(AddOption, SetOption);
    assert_ne!(RemoveOption, ImportOption);
    assert_eq!(Transferred, "Transferred");
    assert_eq!(Error::new("x").to_string(), "x");
}

#[test]
fn xml_matches_the_s3_schema() {
    let mut cfg = NewConfig();
    cfg.AddRule(&Options { Prefix: "p/".into(), ..opts("r1", "1") }).unwrap();
    let xml = quick_xml::se::to_string(&cfg).unwrap();
    assert!(xml.starts_with("<ReplicationConfiguration>"), "{}", xml);
    assert!(xml.contains("<ID>r1</ID>") && xml.contains("<Priority>1</Priority>") && xml.contains("<Prefix>p/</Prefix>"), "{}", xml);
    let back: Config = quick_xml::de::from_str(&xml).unwrap();
    assert_eq!(back, cfg);
}
