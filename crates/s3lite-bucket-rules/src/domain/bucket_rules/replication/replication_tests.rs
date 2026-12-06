use super::*;
use std::io::{self, Read};

const ARCHIVE_ARN: &str = "arn:s3lite:replication::archive";
const DISASTER_ARN: &str = "arn:s3lite:replication::disaster";

fn destination(arn: &str) -> Destination {
    super::destination::parse_destination(arn).unwrap()
}

fn rule(priority: i32, arn: &str, prefix: &str) -> Rule {
    Rule {
        priority,
        id: format!("replica-{priority}"),
        status: ENABLED.into(),
        destination: destination(arn),
        filter: Filter {
            prefix: prefix.into(),
            ..Default::default()
        },
        delete_marker_replication: DeleteMarkerReplication {
            status: DISABLED.into(),
        },
        delete_replication: DeleteReplication {
            status: DISABLED.into(),
        },
        source_selection_criteria: SourceSelectionCriteria {
            replica_modifications: ReplicaModifications { status: ENABLED.into() },
        },
        ..Default::default()
    }
}

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn replication_xml_round_trips_defaults_explicit_statuses_and_storage_classes() {
    let xml = r#"<ReplicationConfiguration><Role>backup-role</Role>
        <Rule><ID>legacy-target</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:aws:s3:::archive</Bucket><StorageClass>STANDARD</StorageClass></Destination><Filter><Prefix>reports/</Prefix></Filter></Rule>
        <Rule><Status>Disabled</Status><Priority>2</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Destination><Bucket>arn:s3lite:replication::secondary</Bucket><StorageClass>REDUCED_REDUNDANCY</StorageClass></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Disabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule>
        <Rule><Priority>3</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination><SourceSelectionCriteria/><DeleteReplication/><ExistingObjectReplication/></Rule>
        </ReplicationConfiguration>"#;
    let config = parse_config(&mut xml.as_bytes()).unwrap();
    let first = &config.rules[0];
    assert_eq!(first.destination.bucket, "archive");
    assert_eq!(first.destination.to_string(), "arn:aws:s3:::archive");
    assert_eq!(first.destination.storage_class, "STANDARD");
    assert!(first.destination.is_valid_storage_class());
    assert_eq!(first.source_selection_criteria.replica_modifications.status, ENABLED);
    assert_eq!(first.delete_replication.status, DISABLED);
    assert!(first.existing_object_replication.is_blank());
    let second = &config.rules[1];
    assert_eq!(second.destination.storage_class, "REDUCED_REDUNDANCY");
    assert!(second.destination.is_valid_storage_class());
    assert_eq!(second.source_selection_criteria.replica_modifications.status, DISABLED);
    assert_eq!(second.delete_replication.status, ENABLED);
    assert_eq!(second.existing_object_replication.status, ENABLED);
    assert!(second.ensure_valid("source", false).is_ok());
    let third = &config.rules[2];
    assert_eq!(third.source_selection_criteria.replica_modifications.status, ENABLED);
    assert_eq!(third.delete_replication.status, DISABLED);
    assert_eq!(third.existing_object_replication.status, DISABLED);
    assert!(third.existing_object_replication.ensure_valid().is_ok());
    let encoded = quick_xml::se::to_string(&config).unwrap();
    assert!(encoded.contains("<Filter><Prefix>reports/</Prefix></Filter>"));
    let restored = parse_config(&mut encoded.as_bytes()).unwrap();
    assert_eq!(restored.rules[0].destination, first.destination);
    assert_eq!(restored.rules[1], config.rules[1]);
    assert!(
        first
            .destination
            .ensure_valid("another-bucket")
            .unwrap_err()
            .to_string()
            .contains("bucket name does not match")
    );
    let empty = Destination::default();
    assert_eq!(
        empty.ensure_valid("archive").unwrap_err().to_string(),
        "invalid destination"
    );
    assert!(SourceSelectionCriteria::default().ensure_valid().is_ok());
    assert_eq!(
        quick_xml::se::to_string(&SourceSelectionCriteria::default()).unwrap(),
        "<SourceSelectionCriteria/>"
    );
}

#[test]
fn replication_xml_rejects_malformed_destinations_and_propagates_read_errors() {
    for (body, diagnostic) in [
        (
            "<Destination><Bucket>archive</Bucket></Destination>",
            "invalid destination",
        ),
        (
            "<Destination><Bucket>arn:aws:s3:::archive</Bucket><StorageClass>GLACIER</StorageClass></Destination>",
            "unknown storage class",
        ),
        (
            "<Destination><Bucket>arn:aws:s3:::archive</Bucket><Bucket>arn:aws:s3:::other</Bucket></Destination>",
            "duplicate field",
        ),
        (
            "<DeleteReplication><Status>Enabled</Status><Status>Disabled</Status></DeleteReplication>",
            "duplicate field",
        ),
        (
            "<ExistingObjectReplication><Status>Enabled</Status><Status>Disabled</Status></ExistingObjectReplication>",
            "duplicate field",
        ),
        (
            "<SourceSelectionCriteria><ReplicaModifications/><ReplicaModifications/></SourceSelectionCriteria>",
            "duplicate field",
        ),
    ] {
        let xml = format!("<ReplicationConfiguration><Rule>{body}</Rule></ReplicationConfiguration>");
        let error = parse_config(&mut xml.as_bytes()).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    assert!(parse_config(&mut b"<ReplicationConfiguration><Rule>".as_slice()).is_err());
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("replication rules unavailable"))
        }
    }
    assert_eq!(
        parse_config(&mut Unreadable).unwrap_err().to_string(),
        "replication rules unavailable"
    );
}

#[test]
fn replication_validation_rejects_rule_conflicts_and_resolves_legacy_destinations() {
    let first = rule(2, ARCHIVE_ARN, "reports/");
    let second = rule(1, DISASTER_ARN, "reports/");
    let empty = Config::default();
    assert!(
        empty
            .ensure_valid("source", false)
            .unwrap_err()
            .to_string()
            .contains("at least one rule")
    );
    let many = Config {
        rules: vec![first.clone(); 1001],
        ..Default::default()
    };
    let error = many.ensure_valid("source", false).unwrap_err();
    assert_eq!(
        error.downcast_ref::<Error>().unwrap().clone().error(),
        "Replication configuration allows a maximum of 1000 rules"
    );
    assert_eq!(Error { err: None }.error(), "replication: cause <nil>");
    let multi = Config {
        rules: vec![first.clone(), second.clone()],
        ..Default::default()
    };
    multi.ensure_valid("source", false).unwrap();
    let legacy_multi = Config {
        role_arn: ARCHIVE_ARN.into(),
        ..multi
    };
    assert!(
        legacy_multi
            .ensure_valid("source", false)
            .unwrap_err()
            .to_string()
            .contains("multiple targets")
    );
    let duplicate = Config {
        rules: vec![
            first.clone(),
            Rule {
                priority: first.priority,
                ..second
            },
        ],
        ..Default::default()
    };
    assert!(
        duplicate
            .ensure_valid("source", false)
            .unwrap_err()
            .to_string()
            .contains("duplicate priority")
    );
    let missing_arn = Config {
        rules: vec![rule(1, "arn:aws:s3:::archive", "")],
        ..Default::default()
    };
    assert!(
        missing_arn
            .ensure_valid("source", false)
            .unwrap_err()
            .to_string()
            .contains("Missing required parameter `Destination`")
    );
    let legacy = Config {
        role_arn: ARCHIVE_ARN.into(),
        ..missing_arn
    };
    legacy.ensure_valid("source", false).unwrap();
    assert!(
        legacy
            .ensure_valid("archive", true)
            .unwrap_err()
            .to_string()
            .contains("cannot be the same")
    );
    legacy.ensure_valid("archive", false).unwrap();
    let tagged_marker = Rule {
        delete_marker_replication: DeleteMarkerReplication { status: ENABLED.into() },
        filter: Filter {
            tag: tag("team", "finance"),
            ..Default::default()
        },
        ..first.clone()
    };
    assert!(
        tagged_marker
            .ensure_valid("source", false)
            .unwrap_err()
            .to_string()
            .contains("any Tag filter")
    );
    for (entry, expected) in [
        (
            Rule {
                id: "x".repeat(256),
                ..first.clone()
            },
            "ID must be less",
        ),
        (
            Rule {
                status: "".into(),
                ..first.clone()
            },
            "Status should not be empty",
        ),
        (
            Rule {
                status: "unknown".into(),
                ..first.clone()
            },
            "Status must be set",
        ),
        (
            Rule {
                priority: -1,
                ..first.clone()
            },
            "Priority must be specified",
        ),
        (
            Rule {
                delete_marker_replication: DeleteMarkerReplication::default(),
                ..first.clone()
            },
            "DeleteMarkerReplication must be specified",
        ),
        (
            Rule {
                delete_marker_replication: DeleteMarkerReplication {
                    status: "unknown".into(),
                },
                ..first.clone()
            },
            "Delete marker replication status is invalid",
        ),
        (
            Rule {
                delete_replication: DeleteReplication::default(),
                ..first.clone()
            },
            "Delete replication must be specified",
        ),
        (
            Rule {
                delete_replication: DeleteReplication {
                    status: "unknown".into(),
                },
                ..first.clone()
            },
            "Delete replication is either",
        ),
        (
            Rule {
                existing_object_replication: ExistingObjectReplication {
                    status: "unknown".into(),
                },
                ..first.clone()
            },
            "Existing object replication status is invalid",
        ),
        (
            Rule {
                source_selection_criteria: SourceSelectionCriteria {
                    replica_modifications: ReplicaModifications {
                        status: "unknown".into(),
                    },
                },
                ..first.clone()
            },
            "Invalid ReplicaModification status",
        ),
        (
            Rule {
                filter: Filter {
                    prefix: "reports/".into(),
                    tag: tag("team", "finance"),
                    ..Default::default()
                },
                ..first
            },
            "Filter must have exactly one",
        ),
    ] {
        let error = entry.ensure_valid("source", false).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn replication_filter_validation_checks_forms_and_tag_limits() {
    let mut empty = Filter::default();
    assert!(empty.is_blank());
    assert_eq!(quick_xml::se::to_string(&empty).unwrap(), "<Filter><Prefix/></Filter>");
    assert!(empty.test_tags(""));
    let group = And {
        prefix: "reports/".into(),
        tags: vec![tag("team", "finance")],
    };
    let both = Filter {
        and: group.clone(),
        tag: tag("team", "finance"),
        ..Default::default()
    };
    assert!(both.ensure_valid().is_err());
    let both = Filter {
        and: group.clone(),
        prefix: "other/".into(),
        ..Default::default()
    };
    assert!(both.ensure_valid().is_err());
    let duplicate = Filter {
        and: And {
            tags: vec![tag("team", "finance"), tag("team", "sales")],
            ..group.clone()
        },
        ..Default::default()
    };
    assert!(!duplicate.is_blank());
    assert!(
        duplicate
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .contains("Duplicate Tag Keys")
    );
    let bad_and = Filter {
        and: And {
            tags: vec![tag("", "unused")],
            ..group.clone()
        },
        ..Default::default()
    };
    assert!(bad_and.ensure_valid().unwrap_err().to_string().contains("TagKey"));
    let mut single = Filter {
        tag: tag("team", "finance"),
        ..Default::default()
    };
    assert!(!single.is_blank());
    assert_eq!(single.tag.to_string(), "team=finance");
    assert!(single.test_tags("team=finance"));
    assert!(!single.test_tags("team=sales"));
    assert!(!single.test_tags(""));
    assert!(!single.test_tags("team=%ZZ"));
    assert!(
        quick_xml::se::to_string(&single)
            .unwrap()
            .contains("<Tag><Key>team</Key><Value>finance</Value></Tag>")
    );
    let and = Filter {
        and: group,
        ..Default::default()
    };
    assert!(
        quick_xml::se::to_string(&and)
            .unwrap()
            .contains("<And><Prefix>reports/</Prefix>")
    );
    assert!(tag(&"é".repeat(128), &"ê".repeat(256)).ensure_valid().is_ok());
    let bad_key = Filter {
        tag: tag(&"é".repeat(129), "ok"),
        ..Default::default()
    };
    assert!(bad_key.ensure_valid().unwrap_err().to_string().contains("TagKey"));
    assert!(
        tag("team", &"ê".repeat(257))
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .contains("TagValue")
    );
}

#[test]
fn replication_uses_priority_operation_type_and_replica_status_for_eligible_rules() {
    for op in [
        OBJECT_REPLICATION_TYPE,
        HEAL_REPLICATION_TYPE,
        EXISTING_OBJECT_REPLICATION_TYPE,
    ] {
        assert!(op.is_data_replication());
    }
    for op in [
        DELETE_REPLICATION_TYPE,
        METADATA_REPLICATION_TYPE,
        RESYNC_REPLICATION_TYPE,
        ALL_REPLICATION_TYPE,
    ] {
        assert!(!op.is_data_replication());
    }
    let disabled = Rule {
        status: DISABLED.into(),
        ..rule(10, ARCHIVE_ARN, "archive/")
    };
    let low = rule(1, ARCHIVE_ARN, "archive/");
    let high = Rule {
        delete_replication: DeleteReplication { status: ENABLED.into() },
        existing_object_replication: ExistingObjectReplication { status: ENABLED.into() },
        source_selection_criteria: SourceSelectionCriteria {
            replica_modifications: ReplicaModifications {
                status: DISABLED.into(),
            },
        },
        ..rule(7, ARCHIVE_ARN, "archive/")
    };
    let other = Rule {
        existing_object_replication: ExistingObjectReplication {
            status: DISABLED.into(),
        },
        ..rule(3, DISASTER_ARN, "archive/")
    };
    let config = Config {
        rules: vec![low, disabled, high, other],
        ..Default::default()
    };
    assert_eq!(config.has_existing_object_replication(ARCHIVE_ARN), (true, true));
    assert_eq!(config.has_existing_object_replication(DISASTER_ARN), (true, false));
    assert_eq!(config.has_existing_object_replication("unknown"), (false, false));
    assert!(!Config::default().has_active_rules("archive/", true));
    assert!(config.has_active_rules("", false));
    assert!(config.has_active_rules("archive/", false));
    assert!(!config.has_active_rules("uploads/", true));
    assert!(config.filter_actionable_rules(&ObjectOpts::default()).is_empty());
    let mut object = ObjectOpts {
        name: "archive/january.csv".into(),
        op_type: OBJECT_REPLICATION_TYPE,
        ..Default::default()
    };
    let priorities: Vec<_> = config
        .filter_actionable_rules(&object)
        .iter()
        .map(|rule| rule.priority)
        .collect();
    assert_eq!(priorities, [7, 1, 3]);
    let priority_order = Config {
        rules: vec![config.rules[2].clone(), config.rules[0].clone()],
        ..Default::default()
    };
    assert_eq!(
        priority_order
            .filter_actionable_rules(&object)
            .iter()
            .map(|rule| rule.priority)
            .collect::<Vec<_>>(),
        [7, 1]
    );
    let mut targets = config.filter_target_arns(&object);
    targets.sort();
    assert_eq!(targets, [ARCHIVE_ARN, DISASTER_ARN]);
    assert!(config.replicate(&object));
    object.replica = true;
    assert!(!config.replicate(&object));
    object.existing_object = true;
    assert!(!config.replicate(&object));
    object.existing_object = false;
    object.target_arn = DISASTER_ARN.into();
    assert!(config.replicate(&object));
    object.existing_object = true;
    assert!(!config.replicate(&object));
    object.op_type = RESYNC_REPLICATION_TYPE;
    object.name.clear();
    assert_eq!(config.filter_target_arns(&object), [DISASTER_ARN]);
    object.op_type = ALL_REPLICATION_TYPE;
    assert_eq!(config.filter_target_arns(&object), [DISASTER_ARN]);

    object.name = "archive/january.csv".into();
    object.target_arn.clear();
    object.op_type = DELETE_REPLICATION_TYPE;
    object.existing_object = false;
    object.version_id = "00000000-0000-0000-0000-000000000001".into();
    assert!(config.replicate(&object));
    object.delete_marker = true;
    assert!(!config.replicate(&object));
    object.version_id.clear();
    assert!(!config.replicate(&object));
    object.name = "uploads/january.csv".into();
    assert!(!config.replicate(&object));
    object.name = "archive/january.csv".into();
    object.target_arn = "legacy-role".into();
    let legacy = Config {
        role_arn: "legacy-role".into(),
        ..config
    };
    assert_eq!(legacy.filter_target_arns(&object), ["legacy-role"]);
    assert_eq!(legacy.has_existing_object_replication("legacy-role"), (true, true));
}

#[test]
fn replication_status_values_preserve_legacy_wire_names() {
    for (value, expected) in [
        (&*PENDING, "PENDING"),
        (&*COMPLETED, "COMPLETED"),
        (&*COMPLETED_LEGACY, "COMPLETE"),
        (&*FAILED, "FAILED"),
        (&*REPLICA, "REPLICA"),
    ] {
        assert!(!value.empty());
        assert_eq!(value.string(), expected);
        assert_eq!(value.to_string(), expected);
        let data = serde_json::to_string(&value).unwrap();
        assert_eq!(serde_json::from_str::<StatusType>(&data).unwrap(), *value);
    }
    assert!(StatusType::default().empty());
    for (value, retry, expected) in [
        (&*VERSION_PURGE_PENDING, true, "PENDING"),
        (&*VERSION_PURGE_COMPLETE, false, "COMPLETE"),
        (&*VERSION_PURGE_FAILED, true, "FAILED"),
    ] {
        assert!(!value.empty());
        assert_eq!(value.pending(), retry);
        assert_eq!(value.to_string(), expected);
    }
    assert!(VersionPurgeStatusType::default().empty());
}
