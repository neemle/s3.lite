//! `pkg::replication`: rule add / edit / remove semantics and XML shape.
use s3lite_s3client::replication::*;

fn opts(id: &str, priority: &str) -> Options {
    Options { id: id.into(), priority: priority.into(), dest_bucket: "arn:aws:s3:::dst".into(), role_arn: "arn:role".into(), ..Default::default() }
}

#[test]
fn add_rule_fills_defaults_and_role() {
    let mut config = new_config();
    config.add_rule(&opts("r1", "1")).unwrap();
    assert_eq!(config.role, "arn:role");
    let r = &config.rules[0];
    assert_eq!((r.id.as_str(), r.priority, r.status.as_str()), ("r1", 1, ENABLED));
    assert_eq!(r.destination.bucket, "arn:aws:s3:::dst");
    assert_eq!(r.delete_marker_replication.status, DISABLED);
    assert_eq!(r.delete_replication.status, DISABLED);
    assert_eq!(r.existing_object_replication.status, DISABLED);
    assert_eq!(r.source_selection_criteria.replica_modifications.status, ENABLED);
    // generated id when none is given; a second rule does not overwrite the role
    config.add_rule(&Options { role_arn: "other".into(), ..opts("", "2") }).unwrap();
    assert_eq!(config.role, "arn:role");
    assert_eq!(config.rules[1].id.len(), 36);
}

#[test]
fn add_rule_rejects_bad_input() {
    let mut config = new_config();
    assert_eq!(config.add_rule(&opts("r", "x")).unwrap_err().to_string(), "invalid priority");
    assert!(config.add_rule(&Options { dest_bucket: String::new(), ..opts("r", "1") }).is_err());
    assert!(config.add_rule(&Options { rule_status: "bogus".into(), ..opts("r", "1") }).is_err());
    config.add_rule(&opts("r", "1")).unwrap();
    assert_eq!(config.add_rule(&opts("r", "2")).unwrap_err().to_string(), "a rule exists with this ID");
    assert_eq!(config.add_rule(&opts("s", "1")).unwrap_err().to_string(), "a rule exists with this priority");
    assert!(config.add_rule(&Options { replicate_deletes: "maybe".into(), ..opts("t", "3") }).is_err());
    assert_eq!(config.rules.len(), 1);
}

#[test]
fn filters_follow_prefix_and_tag_combinations() {
    let mut config = new_config();
    config.add_rule(&Options { prefix: "p/".into(), ..opts("prefix", "1") }).unwrap();
    assert_eq!(config.rules[0].filter.prefix, "p/");
    config.add_rule(&Options { tag_string: "a=1".into(), ..opts("onetag", "2") }).unwrap();
    assert_eq!(config.rules[1].filter.tag, Tag { key: "a".into(), value: "1".into() });
    config.add_rule(&Options { tag_string: "a=1&b=2".into(), ..opts("twotags", "3") }).unwrap();
    assert_eq!(config.rules[2].filter.and.tags.len(), 2);
    config.add_rule(&Options { prefix: "p/".into(), tag_string: "a=1".into(), ..opts("both", "4") }).unwrap();
    assert_eq!(config.rules[3].filter.and.prefix, "p/");
    assert!(Options::default().tags().unwrap().is_empty());
    assert!(Tag::default().is_blank());
    assert!(And::default().is_empty());
}

#[test]
fn toggles_map_enable_disable_words() {
    let mut config = new_config();
    let o = Options {
        replicate_deletes: "enable".into(),
        replicate_delete_markers: "Enabled".into(),
        replica_sync: "disable".into(),
        existing_object_replicate: "DISABLED".into(),
        storage_class: "STANDARD".into(),
        rule_status: "disable".into(),
        ..opts("t", "1")
    };
    config.add_rule(&o).unwrap();
    let r = &config.rules[0];
    assert_eq!(r.status, DISABLED);
    assert_eq!(r.delete_replication.status, ENABLED);
    assert_eq!(r.delete_marker_replication.status, ENABLED);
    assert_eq!(r.source_selection_criteria.replica_modifications.status, DISABLED);
    assert_eq!(r.existing_object_replication.status, DISABLED);
    assert_eq!(r.destination.storage_class, "STANDARD");
}

#[test]
fn edit_rule_changes_only_what_is_given() {
    let mut config = new_config();
    config.add_rule(&opts("a", "1")).unwrap();
    config.add_rule(&opts("b", "2")).unwrap();
    assert_eq!(config.edit_rule(&Options::default()).unwrap_err().to_string(), "rule ID missing");
    assert!(config.edit_rule(&Options { id: "zzz".into(), ..Default::default() }).unwrap_err().to_string().contains("not found"));
    assert_eq!(config.edit_rule(&Options { id: "a".into(), priority: "2".into(), ..Default::default() }).unwrap_err().to_string(), "a rule exists with this priority");
    assert!(config.edit_rule(&Options { id: "a".into(), priority: "q".into(), ..Default::default() }).is_err());
    config.edit_rule(&Options {
        id: "a".into(),
        priority: "5".into(),
        rule_status: "disable".into(),
        dest_bucket: "arn:aws:s3:::other".into(),
        is_sc_set: true,
        storage_class: "RRS".into(),
        prefix: "x/".into(),
        replicate_deletes: "enable".into(),
        ..Default::default()
    })
    .unwrap();
    let a = &config.rules[0];
    assert_eq!((a.priority, a.status.as_str()), (5, DISABLED));
    assert_eq!(a.destination.bucket, "arn:aws:s3:::other");
    assert_eq!(a.destination.storage_class, "RRS");
    assert_eq!(a.filter.prefix, "x/");
    assert_eq!(a.delete_replication.status, ENABLED);
    // a no-op edit keeps the rule
    let before = config.rules[1].clone();
    config.edit_rule(&Options { id: "b".into(), ..Default::default() }).unwrap();
    assert_eq!(config.rules[1], before);
    config.edit_rule(&Options { id: "b".into(), is_tag_set: true, tag_string: "k=v".into(), ..Default::default() }).unwrap();
    assert_eq!(config.rules[1].filter.tag.key, "k");
}

#[test]
fn remove_rule_clears_role_with_the_last_rule() {
    let mut config = new_config();
    config.add_rule(&opts("a", "1")).unwrap();
    config.add_rule(&opts("b", "2")).unwrap();
    assert_eq!(config.remove_rule(&Options::default()).unwrap_err().to_string(), "rule ID missing");
    assert_eq!(config.remove_rule(&Options { id: "q".into(), ..Default::default() }).unwrap_err().to_string(), "rule with given ID not found");
    config.remove_rule(&Options { id: "a".into(), ..Default::default() }).unwrap();
    assert_eq!(config.role, "arn:role");
    config.remove_rule(&Options { id: "b".into(), ..Default::default() }).unwrap();
    assert!(config.rules.is_empty());
    assert_eq!(config.role, "");
}

#[test]
fn xml_matches_the_s3_schema() {
    let mut cfg = new_config();
    cfg.add_rule(&Options { prefix: "p/".into(), ..opts("r1", "1") }).unwrap();
    let xml = quick_xml::se::to_string(&cfg).unwrap();
    assert!(xml.starts_with("<ReplicationConfiguration>"), "{}", xml);
    assert!(xml.contains("<ID>r1</ID>") && xml.contains("<Priority>1</Priority>") && xml.contains("<Prefix>p/</Prefix>"), "{}", xml);
    let back: Config = quick_xml::de::from_str(&xml).unwrap();
    assert_eq!(back, cfg);
}
