use super::*;

#[test]
fn lifecycle_validation_errors_retain_their_diagnostic_when_copied_for_api_mapping() {
    let error = Lifecycle::default().ensure_valid(&Retention::default()).unwrap_err();
    let typed = error.downcast_ref::<Error>().unwrap();
    assert_eq!(
        typed.clone().error(),
        "Lifecycle configuration should have at least one rule"
    );
    assert_eq!(std::error::Error::source(typed).unwrap().to_string(), typed.error());
    assert_eq!(Error { err: None }.error(), "lifecycle: cause <nil>");
}

#[test]
fn lifecycle_configuration_rejects_duplicate_rules_and_expiration_on_locked_buckets() {
    let unlocked = Retention::default();
    let locked = Retention {
        lock_enabled: true,
        ..Retention::default()
    };
    let good = parse_fields(&format!("<ID>logs</ID>{DAYS}")).unwrap();
    assert!(good.ensure_valid(&locked).is_ok());
    let old = &good.rules[0];
    for (policy, diagnostic) in [
        (Lifecycle::default(), "at least one rule"),
        (
            Lifecycle {
                rules: vec![old.clone(); 1001],
                ..Default::default()
            },
            "1000 rules",
        ),
        (
            Lifecycle {
                rules: vec![old.clone(); 2],
                ..Default::default()
            },
            "Rule ID must be unique",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    id: "x".repeat(256),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "255 characters",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    status: String::new(),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "Status should not be empty",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    status: "Unknown".into(),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "Status must be set",
        ),
    ] {
        assert!(
            policy
                .ensure_valid(&unlocked)
                .unwrap_err()
                .to_string()
                .contains(diagnostic)
        );
    }
    for fields in [
        "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>",
        "<DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>",
    ] {
        let policy = parse_fields(fields).unwrap();
        assert!(policy.ensure_valid(&unlocked).is_ok());
        assert!(
            policy
                .ensure_valid(&locked)
                .unwrap_err()
                .to_string()
                .contains("object locked bucket")
        );
    }
    let tagged_marker = parse_fields(&format!(
        "<Filter>{TAG}</Filter><DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>"
    ))
    .unwrap();
    assert!(
        tagged_marker
            .ensure_valid(&unlocked)
            .unwrap_err()
            .to_string()
            .contains("tags based filtering")
    );
}
