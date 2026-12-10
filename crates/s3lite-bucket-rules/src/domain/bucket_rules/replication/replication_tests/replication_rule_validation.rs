use super::*;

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
