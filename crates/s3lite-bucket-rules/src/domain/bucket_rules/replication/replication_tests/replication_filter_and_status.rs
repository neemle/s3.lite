use super::*;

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
