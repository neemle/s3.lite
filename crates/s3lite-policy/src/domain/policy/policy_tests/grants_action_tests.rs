use super::*;

#[test]
fn matching_denies_win_over_wider_grants_and_ownership() {
    let grant = allow(GET_OBJECT_ACTION, "archive/*");
    let restricted = Statement {
        effect: DENY,
        ..allow(GET_OBJECT_ACTION, "archive/confidential/*")
    };
    let policy = Policy {
        statements: vec![grant, restricted],
        ..Default::default()
    };
    assert!(policy.ensure_valid().is_ok());
    assert!(!policy.is_blank());
    assert!(policy.match_resource("archive/monthly/summary.json"));
    assert!(!policy.match_resource("backup/monthly/summary.json"));
    let read = request(GET_OBJECT_ACTION, "archive", "/monthly/summary.json");
    assert_eq!(policy.decide(&read), AllowDecision);
    assert!(policy.is_allowed(&read));
    let confidential = request(GET_OBJECT_ACTION, "archive", "confidential/summary.json");
    assert_eq!(policy.decide(&confidential), DenyDecision);
    assert_eq!(
        policy.decide(&Args {
            is_owner: true,
            ..confidential.clone()
        }),
        DenyDecision
    );
    assert_eq!(
        policy.decide(&Args {
            deny_only: true,
            ..confidential
        }),
        DenyDecision
    );
    let other = request(PUT_OBJECT_ACTION, "archive", "monthly/summary.json");
    assert_eq!(policy.decide(&other), NoDecision);
    assert!(!policy.is_allowed(&other));
    assert_eq!(
        policy.decide(&Args {
            is_owner: true,
            ..other.clone()
        }),
        AllowDecision
    );
    assert_eq!(
        policy.decide(&Args {
            deny_only: true,
            ..other
        }),
        AllowDecision
    );
    assert!(Policy::default().is_blank());
}

#[test]
fn action_and_resource_exclusions_apply_before_the_allow_decision() {
    let statement = Statement {
        effect: ALLOW,
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        not_resources: new_resource_set(new_resource("archive/confidential/*")),
        ..Default::default()
    };
    assert!(statement.validate_strict().is_ok());
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "archive", "monthly/summary.json")));
    assert!(!statement.is_allowed(&request(PUT_OBJECT_ACTION, "archive", "monthly/summary.json")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "archive", "confidential/summary.json")));
    let output = serde_json::to_string(&statement).unwrap();
    assert_eq!(
        output,
        r#"{"Effect":"Allow","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::archive/confidential/*"]}"#
    );
    let decoded: Statement = serde_json::from_str(&output).unwrap();
    assert!(decoded.equals(&statement));
}

#[test]
fn bucket_policy_changes_require_a_grant_for_the_bucket_itself() {
    let action = Action::from("s3:PutBucketPolicy");
    let args = request(action, "archive-q", "");
    let object_scope = allow(action, "archive-q/*");
    assert!(!object_scope.is_allowed(&args));
    assert!(allow(action, "archive-q").is_allowed(&args));
    // This pattern matches the bare bucket, but the old trailing-slash form did not grant it.
    assert!(!allow(action, "archive-?").is_allowed(&args));
    let deny = Statement {
        effect: DENY,
        ..object_scope
    };
    assert!(!deny.is_allowed(&args));
}

#[test]
fn table_data_grants_use_the_table_id_and_reject_other_tables() {
    let statement = Statement {
        effect: ALLOW,
        actions: new_action_set(Action::from("s3tables:GetTableData")),
        resources: new_resource_set(new_s3_tables_resource("bucket/warehouse/table/daily")),
        ..Default::default()
    };
    assert!(statement.validate_strict().is_ok());
    assert!(statement.is_allowed(&request(
        Action::from("s3tables:GetTableData"),
        "bucket/warehouse",
        "table/daily"
    )));
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse", "daily/metadata/manifest.json")));
    assert!(statement.is_allowed(&request(GET_OBJECT_ACTION, "bucket/warehouse", "table/daily")));
    assert!(!statement.is_allowed(&request(
        GET_OBJECT_ACTION,
        "warehouse",
        "secret/metadata/manifest.json"
    )));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse", "")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "", "daily/data")));
    assert!(!statement.is_allowed(&request(GET_OBJECT_ACTION, "warehouse/extra", "daily/data")));
}

#[test]
fn administrative_sts_and_kms_resources_follow_their_own_scope() {
    let status = Action::from("admin:ServerInfo");
    let quota = Action::from("admin:GetBucketQuota");
    let sts = Action::from("sts:AssumeRoleWithWebIdentity");
    let kms = Action::from("kms:CreateKey");

    let unscoped = allow(status, "ignored");
    assert!(unscoped.validate_strict().is_ok());
    assert!(unscoped.is_allowed(&request(status, "", "")));
    let scoped = allow(quota, "archive");
    assert!(scoped.validate_strict().is_ok());
    assert!(scoped.is_allowed(&request(quota, "archive", "")));
    assert!(!scoped.is_allowed(&request(quota, "backup", "")));

    let sts_statement = Statement {
        effect: ALLOW,
        actions: new_action_set(sts),
        ..Default::default()
    };
    assert!(sts_statement.validate_strict().is_ok());
    assert!(sts_statement.is_allowed(&request(sts, "", "")));

    let kms_statement = Statement {
        effect: ALLOW,
        actions: new_action_set(kms),
        resources: new_resource_set(parse_resource("arn:s3lite:kms:::archive-key").unwrap()),
        ..Default::default()
    };
    assert!(kms_statement.validate_strict().is_ok());
    assert!(kms_statement.is_allowed(&request(kms, "", "")));
    assert!(kms_statement.is_allowed(&request(kms, "archive-key", "")));
    assert!(!kms_statement.is_allowed(&request(kms, "backup-key", "")));
    let older_kms = Statement {
        resources: ResourceSet::default(),
        ..kms_statement
    };
    assert!(older_kms.is_allowed(&request(kms, "backup-key", "")));

    let vector_action = Action::from("s3vectors:ListVectorBuckets");
    let vector = allow(vector_action, "archive");
    assert!(vector.validate_strict().is_ok());
    assert!(vector.is_allowed(&request(vector_action, "archive", "")));
}

#[test]
fn statement_validation_reports_conflicting_fields_and_incompatible_action_scopes() {
    let statement = allow(GET_OBJECT_ACTION, "archive/*");
    let conflicting_actions = Statement {
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        ..statement.clone()
    };
    let conflicting_resources = Statement {
        not_resources: new_resource_set(new_resource("archive/private/*")),
        ..statement.clone()
    };
    let mixed = Statement {
        actions: new_action_set([GET_OBJECT_ACTION, Action::from("admin:ServerInfo")]),
        ..statement.clone()
    };
    let missing_action = Statement {
        actions: ActionSet::default(),
        ..statement.clone()
    };
    let missing_resource = Statement {
        resources: ResourceSet::default(),
        ..statement.clone()
    };
    let invalid_effect = Statement {
        effect: Effect::from("Audit"),
        ..statement.clone()
    };
    for (entry, diagnostic) in [
        (
            conflicting_actions,
            "Action and NotAction cannot be specified in the same statement",
        ),
        (
            conflicting_resources,
            "Resource and NotResource cannot be specified in the same statement",
        ),
        (mixed, "mixing action types in the same statement is not allowed"),
        (missing_action, "Action must not be empty"),
        (missing_resource, "Resource must not be empty"),
        (invalid_effect, "invalid Effect Audit"),
    ] {
        assert_eq!(entry.ensure_valid().unwrap_err().to_string(), diagnostic);
    }
    let admin = allow(Action::from("admin:GetBucketQuota"), "archive");
    let both = Statement {
        not_resources: new_resource_set(new_resource("backup")),
        ..admin.clone()
    };
    assert!(both.is_valid().is_ok());
    assert_eq!(
        both.validate_strict().unwrap_err().to_string(),
        "Resource and NotResource cannot be specified in the same admin statement"
    );
    let mismatched = Statement {
        resources: new_resource_set(parse_resource("arn:s3lite:kms:::archive-key").unwrap()),
        ..admin
    };
    assert!(
        mismatched
            .validate_strict()
            .unwrap_err()
            .to_string()
            .ends_with("type is not S3")
    );
    let wrong_kms = allow(Action::from("kms:CreateKey"), "archive");
    assert!(
        wrong_kms
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .ends_with("type is not KMS")
    );
    let wrong_table = allow(Action::from("s3tables:GetTableData"), "archive");
    assert!(
        wrong_table
            .ensure_valid()
            .unwrap_err()
            .to_string()
            .ends_with("type is not S3 Tables")
    );
}
